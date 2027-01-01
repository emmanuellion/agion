"""Rapport de diagnostic d'un passage : pourquoi des essais échouent, et où Agion perd du temps.

    python report.py ~/agion-bench/runs/NOM [--reference trials.csv.gz] [--compare claude-code pi]

Écrit dans le dossier du passage :
  rapport.md     les causes d'échec, les tâches que les autres réussissent, les outils en erreur, le temps
  essais.csv     une ligne par essai
  echecs/        une page par échec : la fin du travail, la réponse, les tests ratés

La référence est le fichier public des essais des autres agents avec le même modèle :
https://huggingface.co/buckets/joelniklaus/harness-leaderboard (results/trials.csv.gz)
"""
import argparse
import collections
import csv
import datetime
import gzip
import json
import os
import pathlib
import re
import statistics

SETUP, SERVICE, BUDGET, TIME, STEPS, CRASH, CHECKER, WRONG, UNJUDGED = (
    "environnement", "service du modèle", "budget atteint", "temps écoulé", "limite d'étapes ou boucle", "plantage d'Agion", "vérification impossible", "travail rendu faux", "à noter")
NOT_AGION = {SETUP, SERVICE, BUDGET, CHECKER}
EDITS = {"write_file", "edit_file", "apply_patch"}
RUNS = {"run_command", "run_python", "command_status", "diagnostics"}


def text(path):
    return path.read_text("utf-8", "replace") if path.is_file() else ""


def seconds(timing):
    if not timing or not timing.get("started_at") or not timing.get("finished_at"):
        return None
    start, end = (datetime.datetime.fromisoformat(timing[key].replace("Z", "+00:00")) for key in ("started_at", "finished_at"))
    return (end - start).total_seconds()


def error_of(message):
    """Le message d'un appel d'outil raté, sans ce qui change d'une fois à l'autre."""
    if not (message.get("meta") or {}).get("is_error"):
        return None
    try:
        error = json.loads(message["content"])["error"]
    except (ValueError, KeyError, TypeError):
        error = message.get("content") or ""
    error = re.sub(r"(/[\w.@+-]+)+/?", "CHEMIN", str(error).strip().split("\n")[0])
    return re.sub(r"\d+", "N", error)[:140]


def of_service(call):
    """Une panne du service, pas une demande mal faite par Agion."""
    return bool(call.get("error")) and call.get("status") not in (400, 413, 422)


def lost(calls):
    """Les secondes de l'essai passées à attendre un service en panne."""
    total, since = 0.0, None
    for call in calls:
        if of_service(call):
            since = call["ts"] if since is None else since
        elif since is not None:
            total, since = total + call["ts"] - since, None
    return total + (calls[-1]["ts"] + (calls[-1].get("seconds") or 0) - since if since is not None else 0)


def cause(result, report, output, calls, reward):
    if reward == 1:
        return ""
    kind = (result.get("exception_info") or {}).get("exception_type", "")
    if not result.get("agent_execution") or kind == "CancelledError":
        return SETUP
    if any(call.get("error") == "budget" for call in calls):
        return BUDGET
    if not calls or lost(calls) > 60:
        return SERVICE
    if kind == "AgentTimeoutError":
        return TIME
    if report is None or report.get("stop") == "error":
        return SERVICE if of_service(calls[-1]) else CRASH
    if report.get("stop") in ("limit", "loop"):
        return STEPS
    if reward is None:
        return UNJUDGED if os.environ.get("UNJUDGED") else CHECKER
    return WRONG


def read_trial(folder, calls):
    result = json.loads(text(folder / "result.json"))
    output = text(folder / "agent/sortie.txt")
    line = next((row for row in reversed(output.splitlines()) if row.startswith("RESULT ")), None)
    report = json.loads(line[7:]) if line else None
    messages = json.loads(text(folder / "agent/trace.json") or "{}").get("messages", [])
    reward = ((result.get("verifier_result") or {}).get("rewards") or {}).get("reward")
    tools = [message for message in messages if message["role"] == "tool"]
    errors = [(message.get("name"), error) for message in tools if (error := error_of(message))]
    asked = collections.Counter((message.get("name"), json.dumps((message.get("meta") or {}).get("args"), sort_keys=True)) for message in tools)
    failed_commands = sum(1 for message in tools if message.get("name") == "run_command" and re.search(r'"exit_code":(?!0\b|null)', message.get("content") or ""))
    # A-t-il relancé quelque chose après sa dernière modification ?
    names = [message.get("name") for message in tools]
    last_edit = max((index for index, name in enumerate(names) if name in EDITS), default=None)
    agent_s = seconds(result.get("agent_execution"))
    limit = ((result.get("exception_info") or {}).get("exception_message") or "")
    return {
        "task": result["task_name"].split("/")[-1], "trial": folder.name, "reward": reward,
        "cause": cause(result, report, output, calls, reward), "exception": (result.get("exception_info") or {}).get("exception_type", ""),
        "stop": (report or {}).get("stop", ""), "steps": sum(1 for message in messages if message["role"] == "assistant"),
        "tools": len(tools), "tool_errors": len(errors), "failed_commands": failed_commands,
        "repeats": sum(count - 1 for (name, _), count in asked.items() if count > 1 and name != "command_status"),
        "compactions": output.count("\nCOMPACTED") + output.startswith("COMPACTED"),
        "checked_after_edit": "" if last_edit is None else int(any(name in RUNS for name in names[last_edit + 1:])),
        "agent_s": agent_s and round(agent_s), "model_s": round(sum(call.get("seconds") or 0 for call in calls)),
        "tool_s": round(sum((message.get("meta") or {}).get("duration_ms") or 0 for message in tools) / 1000),
        "slowest_tool_s": round(max(((message.get("meta") or {}).get("duration_ms") or 0 for message in tools), default=0) / 1000),
        "calls": len(calls), "service_errors": sum(1 for call in calls if call.get("error")),
        "cut_answers": sum(1 for call in calls if call.get("finish") == "length"),
        "in": sum(call.get("in") or 0 for call in calls), "cached": sum(call.get("cached") or 0 for call in calls),
        "out": sum(call.get("out") or 0 for call in calls), "cost": round(sum(call.get("cost") or 0 for call in calls), 5),
    }, errors, collections.Counter(names), messages, report, output, limit


def digest(row, messages, report, output, folder, limit):
    """La page d'un échec : de quoi comprendre sans ouvrir la trace."""
    tests = text(folder / "verifier/test-stdout.txt")
    failing = [line for line in tests.splitlines() if re.match(r"(FAILED|ERROR)\b|E  ", line)]
    parts = [f"# {row['trial']}", f"Cause : {row['cause']}. {row['steps']} étapes, {row['agent_s']} s, {row['tool_errors']} erreurs d'outil. {limit}".strip(),
             "## Demande", text(folder / "agent/demande.md").strip()[:4000],
             "## Tests ratés", "```\n" + ("\n".join(failing[:60]) or tests[-3000:]) + "\n```", "## Les 12 derniers pas"]
    for message in messages[-24:]:
        for call in message.get("tool_calls") or []:
            parts.append(f"- {call['function']['name']} `{call['function']['arguments'][:300]}`")
        if message["role"] == "tool":
            parts.append("  ```\n  " + (message.get("content") or "")[:500].replace("\n", "\n  ") + "\n  ```")
    parts += ["## Réponse finale", str((report or {}).get("answer") or "(aucune)")[:4000]]
    warnings = [line for line in output.splitlines() if line.startswith(("WARNING", "FAILED"))]
    if warnings or (report or {}).get("error"):
        parts += ["## Avertissements", "\n".join(warnings[-20:]), str((report or {}).get("error") or "")]
    return "\n\n".join(parts) + "\n"


def table(head, rows):
    return "\n".join(["| " + " | ".join(head) + " |", "|" + "---|" * len(head)] + ["| " + " | ".join(str(cell).replace("|", "\\|") for cell in row) + " |" for row in rows])


def percent(part, whole):
    return f"{100 * part / whole:.0f} %" if whole else "-"


def reference(path):
    """{agent: {tâche: [réussite, ...]}} avec le même modèle et le même effort."""
    found = collections.defaultdict(lambda: collections.defaultdict(list))
    with gzip.open(path, "rt", encoding="utf-8") as file:
        for row in csv.DictReader(file):
            if row["benchmark"] == "terminal-bench-2.1" and "DeepSeek-V4.1-Flash" in row["model"] and row["effort"] == "high" and row["verdict"] in ("pass", "fail"):
                found[row["harness"]][row["task"]].append(row["verdict"] == "pass")
    return found


def rate(tasks, names):
    """La moyenne des taux par tâche : chaque tâche compte autant, quel que soit son nombre d'essais."""
    rates = [statistics.mean(tasks[name]) for name in names if tasks.get(name)]
    return statistics.mean(rates) if rates else None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("run", type=pathlib.Path)
    parser.add_argument("--reference", type=pathlib.Path)
    parser.add_argument("--compare", nargs="+", default=["claude-code", "deepseek-harness", "pi", "oh-my-pi"])
    args = parser.parse_args()
    calls = collections.defaultdict(list)
    for line in text(args.run / "calls.jsonl").splitlines():
        call = json.loads(line)
        calls[call["trial"]].append(call)

    rows, by_message, by_tool, used = [], collections.Counter(), collections.Counter(), collections.Counter()
    pages = args.run / "echecs"
    pages.mkdir(exist_ok=True)
    for old in pages.glob("*.md"):
        old.unlink()
    for path in sorted(args.run.glob("jobs/*/*/result.json")):
        row, errors, names, messages, report, output, limit = read_trial(path.parent, calls[path.parent.name])
        rows.append(row)
        used += names
        by_message.update(errors)
        by_tool.update(name for name, _ in errors)
        if row["reward"] != 1:
            (pages / f"{row['trial']}.md").write_text(digest(row, messages, report, output, path.parent, limit), encoding="utf-8")
    if not rows:
        raise SystemExit("aucun essai fini")
    with (args.run / "essais.csv").open("w", newline="", encoding="utf-8") as file:
        writer = csv.DictWriter(file, rows[0])
        writer.writeheader()
        writer.writerows(rows)

    # Un essai que le service ou la machine a fait échouer ne juge pas Agion : il est à refaire.
    judged = [row for row in rows if row["cause"] not in NOT_AGION]
    passed = [row for row in judged if row["reward"] == 1]
    ours = collections.defaultdict(list)
    for row in judged:
        ours[row["task"]].append(row["reward"] == 1)
    out = [f"# {args.run.name}", f"{len(passed)} réussites sur {len(judged)} essais jugés ({percent(len(passed), len(judged))}), {len(rows) - len(judged)} à refaire. "
           f"{len(ours)} tâches. Coût : {sum(row['cost'] for row in rows):.2f} $."]

    causes = collections.Counter(row["cause"] for row in rows if row["cause"])
    out += ["## Causes d'échec", table(["Cause", "Essais", "Tâches"], [
        (name, count, ", ".join(sorted({row["task"] for row in rows if row["cause"] == name}))) for name, count in causes.most_common()])]

    if args.reference:
        others = reference(args.reference)
        names = sorted(ours)
        out += ["## Face aux autres agents, sur les mêmes tâches", table(["Agent", "Réussite", "Tâches connues"], [
            ("**Agion**", f"{100 * (rate(ours, names) or 0):.1f} %", len(names))] + [
            (agent, f"{100 * value:.1f} %", sum(1 for name in names if others[agent].get(name)))
            for agent in args.compare if agent in others and (value := rate(others[agent], names)) is not None])]
        gaps = []
        for name in names:
            rates = [statistics.mean(others[agent][name]) for agent in args.compare if agent in others and others[agent].get(name)]
            if rates and statistics.mean(rates) - statistics.mean(ours[name]) >= 0.3:
                why = collections.Counter(row["cause"] for row in judged if row["task"] == name and row["cause"])
                gaps.append((statistics.mean(rates) - statistics.mean(ours[name]), name, f"{sum(ours[name])}/{len(ours[name])}", f"{100 * statistics.mean(rates):.0f} %", ", ".join(why)))
        out += ["## Retards d'Agion", "Tâches où les autres réussissent au moins 30 points de plus. Avec 3 essais par tâche, une ligne seule peut être du hasard : chercher ce qui revient.",
                table(["Tâche", "Agion", "Les autres", "Cause"], [gap[1:] for gap in sorted(gaps, reverse=True)])]

    out += ["## Outils en erreur", table(["Outil", "Appels", "Erreurs", "Part"], [(name, used[name], count, percent(count, used[name])) for name, count in by_tool.most_common(15)]),
            table(["Fois", "Outil", "Message"], [(count, name, message) for (name, message), count in by_message.most_common(25)])]

    def middle(group, key):
        values = [row[key] for row in group if isinstance(row[key], (int, float))]
        return round(statistics.median(values), 3) if values else "-"
    lost = [row for row in judged if row["reward"] != 1]
    keys = [("Étapes", "steps"), ("Durée (s)", "agent_s"), ("Attente du modèle (s)", "model_s"), ("Outils (s)", "tool_s"), ("Appel d'outil le plus long (s)", "slowest_tool_s"),
            ("Erreurs d'outil", "tool_errors"), ("Commandes au code non nul", "failed_commands"), ("Appels identiques refaits", "repeats"), ("Résumés du contexte", "compactions"),
            ("Réponses coupées", "cut_answers"), ("Erreurs du service", "service_errors"), ("Tokens lus", "in"), ("Tokens écrits", "out"), ("Coût ($)", "cost")]
    out += ["## Médianes", table(["", "Réussis", "Ratés"], [(label, middle(passed, key), middle(lost, key)) for label, key in keys])]
    unchecked = [sum(1 for row in group if row["checked_after_edit"] == 0) for group in (passed, lost)]
    out += [f"Rien relancé après la dernière modification : {unchecked[0]} réussis sur {len(passed)}, {unchecked[1]} ratés sur {len(lost)}."]
    out += ["## Essais les plus chers", table(["Essai", "Réussi", "Étapes", "Durée (s)", "Coût ($)"], [
        (row["trial"], "oui" if row["reward"] == 1 else "non", row["steps"], row["agent_s"], row["cost"]) for row in sorted(rows, key=lambda row: -row["cost"])[:10]])]
    (args.run / "rapport.md").write_text("\n\n".join(out) + "\n", encoding="utf-8")
    print(out[1], "\n", args.run / "rapport.md")


if __name__ == "__main__":
    main()
