#!/usr/bin/env python3
"""Compare des agents sur les mêmes tâches, avec le même modèle.

    python evals/compare/compare.py --self-test
    python evals/compare/compare.py --agents agion pi --runs 3 --out evals/results/2026-12-22-comparaison

Voir evals/README.md. La clé d'API est lue dans la config d'Agion et passe par
l'environnement : elle n'est ni affichée, ni écrite.
"""
import argparse
import collections
import concurrent.futures
import json
import math
import os
import pathlib
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
import uuid

import hard  # noqa: F401 (ajoute ses tâches à TASKS)
from tasks import TASKS

ROOT = pathlib.Path(__file__).resolve().parents[2]
DATA = {"win32": pathlib.Path(os.environ.get("APPDATA", "")), "darwin": pathlib.Path.home() / "Library/Application Support"}
CONFIG = DATA.get(sys.platform, pathlib.Path.home() / ".local/share") / "com.agion.app/config.json"


def options():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--agents", nargs="+", default=["agion"], help="agion, pi, ou NOM=COMMANDE avec {workspace} et {prompt_file}")
    p.add_argument("--runs", type=int, default=1)
    p.add_argument("--jobs", type=int, default=4, help="tâches lancées en même temps")
    p.add_argument("--filter", default="", help="ne garder que les tâches dont le nom contient un de ces textes, séparés par des virgules")
    p.add_argument("--hard", action="store_true", help="seulement les tâches difficiles")
    p.add_argument("--timeout", type=int, default=420, help="secondes par tâche")
    p.add_argument("--config", type=pathlib.Path, default=CONFIG, help="config.json d'Agion")
    p.add_argument("--profile", help="id de la connexion (celle qui est active par défaut)")
    p.add_argument("--model", help="autre modèle de cette connexion")
    p.add_argument("--agion-bin", type=pathlib.Path, default=ROOT / "src-tauri/target/release" / ("agion-eval" + ".exe" * (sys.platform == "win32")))
    p.add_argument("--pi-dir", type=pathlib.Path, help="dossier où « npm install @earendil-works/pi-coding-agent » a été lancé")
    p.add_argument("--out", type=pathlib.Path, help="dossier des résultats")
    p.add_argument("--self-test", action="store_true", help="vérifie les tâches elles-mêmes, sans modèle")
    return p.parse_args()


def stop(process):
    """Arrête l'agent et ce qu'il a lancé."""
    if sys.platform == "win32":
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(process.pid)], capture_output=True)
    else:
        os.killpg(process.pid, 9)
    process.wait()


def launch(command, cwd, env, timeout):
    # La sortie va dans un fichier : un serveur oublié par l'agent garderait un tube ouvert.
    with tempfile.TemporaryFile() as out:
        process = subprocess.Popen(command, cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=out, stderr=subprocess.STDOUT, start_new_session=True)
        try:
            process.wait(timeout)
            late = False
        except subprocess.TimeoutExpired:
            stop(process)
            late = True
        out.seek(0)
        return out.read().decode("utf-8", "replace"), late


class Agion:
    def __init__(self, opts, profile, name="agion"):
        self.bin, self.config, self.profile = opts.agion_bin.resolve(), opts.config, profile
        assert self.bin.is_file(), f"{self.bin} absent : cargo build --release --bin agion-eval"

    def command(self, workspace, prompt_file, scratch):
        config = scratch / "config.json"
        config.write_text(json.dumps(self.profile["config"]), encoding="utf-8")
        return ([str(self.bin), "--workspace", str(workspace), "--prompt-file", str(prompt_file), "--resource-dir", str(ROOT / "src-tauri/resources")],
                {"AGION_EVAL_USER_CONFIG": str(config), "AGION_EVAL_PROFILE": self.profile["id"], "AGION_EVAL_KEY": self.profile["key"],
                 "AGION_EVAL_TRACE": str(scratch / "trace.json")})

    def report(self, text):
        line = next((line for line in text.splitlines() if line.startswith("RESULT ")), None)
        return json.loads(line[7:]) if line else {"stop": "crash", "error": text[-400:]}


class Pi:
    def __init__(self, opts, profile):
        package = (opts.pi_dir or ROOT) / "node_modules/@earendil-works/pi-coding-agent"
        assert package.is_dir(), "Pi absent : voir --pi-dir"
        found = json.loads((package / "package.json").read_text(encoding="utf-8"))["bin"]
        self.cli = (package / (found if isinstance(found, str) else found["pi"])).resolve()
        self.profile = profile

    def command(self, workspace, prompt_file, scratch):
        p = self.profile
        (scratch / "models.json").write_text(json.dumps({"providers": {"eval": {
            "baseUrl": p["base_url"], "api": "openai-completions", "apiKey": "$EVAL_API_KEY",
            "headers": {name: value.replace("{key}", "$EVAL_API_KEY").replace("{conversation}", str(uuid.uuid4())) for name, value in p["headers"].items() if value},
            "models": [{"id": p["model"], "reasoning": True, "contextWindow": p["window"], "maxTokens": 32000}]}}}), encoding="utf-8")
        return (["node", str(self.cli), "--agent-dir", str(scratch), "--offline", "--no-session", "--mode", "json", "--provider", "eval",
                 "--model", p["model"], "--thinking", p["effort"], "--", prompt_file.read_text(encoding="utf-8")], {"EVAL_API_KEY": p["key"]})

    def report(self, text):
        out = collections.Counter()
        tools, answer, error, stop_reason = [], None, None, "crash"
        for line in text.split("\n"):
            try:
                event = json.loads(line)
            except ValueError:
                continue
            message = event.get("message") or {}
            if event.get("type") == "tool_execution_end":
                tools.append(event.get("toolName"))
                out["tool_errors"] += bool(event.get("isError"))
            if event.get("type") == "agent_settled":
                stop_reason = "answer"
            if event.get("type") == "message_end" and message.get("role") == "assistant":
                usage = message.get("usage") or {}
                out["steps"] += 1
                out["cached"] += usage.get("cacheRead", 0)
                out["prompt"] += usage.get("input", 0) + usage.get("cacheRead", 0) + usage.get("cacheWrite", 0)
                out["output"] += usage.get("output", 0)
                error = message.get("errorMessage") or error
                answer = "".join(c.get("text", "") for c in message.get("content", []) if c.get("type") == "text") or answer
        return {"stop": stop_reason, "error": error or (text[-400:] if stop_reason == "crash" else None), "tools": tools, "answer": answer, **out}


class Command:
    """Un autre agent, décrit par sa ligne de commande. Seule la réussite et la durée sont mesurées."""

    def __init__(self, template):
        self.template = template

    def command(self, workspace, prompt_file, scratch):
        import shlex
        parts = shlex.split(self.template, posix=True)
        return [part.replace("{workspace}", str(workspace)).replace("{prompt_file}", str(prompt_file)) for part in parts], {}

    def report(self, text):
        return {"stop": "answer", "answer": text[-400:]}


def profile_of(opts):
    config = json.loads(opts.config.read_text(encoding="utf-8-sig"))
    wanted = opts.profile or config["model"]["active_profile"]
    found = next(p for p in config["model"]["profiles"] if p["id"] == wanted)
    if opts.model:
        found["model"] = opts.model
    key, found["api_key"] = found["api_key"], ""
    # Les réglages de l'agent sont ceux de l'app ; ce qui est personnel n'est pas écrit.
    config["tools"].update(mcp_servers=[], brave_api_key="", tavily_api_key="")
    for other in config["model"]["profiles"]:
        other["api_key"] = ""
    config["agent"].update(custom_instructions="", always_allow=[])
    config["plugins"] = []  # Leurs valeurs peuvent être des clés.
    return {"config": config, "id": wanted, "key": key, "model": found["model"], "base_url": found["base_url"], "headers": found.get("headers", {}),
            "window": found["context_window"], "effort": config["agent"]["reasoning_effort"].replace("none", "off")}


def judge(task, workspace):
    try:
        task.check(workspace)
        return None
    except Exception as error:  # Un travail absent ou illisible est un échec comme un autre.
        return f"{type(error).__name__} : {error}"[:600]


def attempt(root, name, agent, task_name, run, timeout, out):
    task, here = TASKS[task_name], root / f"{name}-{task_name}-{run}"
    workspace, scratch = here / "travail", here / "agent"
    workspace.mkdir(parents=True), scratch.mkdir()
    task.setup(workspace)
    prompt_file = scratch / "prompt.md"
    prompt_file.write_text(task.__doc__, encoding="utf-8")
    command, extra = agent.command(workspace, prompt_file, scratch)
    started = time.perf_counter()
    text, late = launch(command, workspace, {**os.environ, **extra}, timeout)
    seconds = time.perf_counter() - started
    report = agent.report(text)
    if late:
        report["stop"] = "timeout"
    failure = judge(task, workspace)
    if out:
        # La conversation d'Agion, sinon ce que l'agent a affiché : pour comprendre un échec ou un détour.
        trace, target = scratch / "trace.json", out / "traces" / f"{name}-{task_name}-{run}"
        target.parent.mkdir(parents=True, exist_ok=True)
        if trace.is_file():
            shutil.copy(trace, target.with_suffix(".json"))
        else:
            target.with_suffix(".txt").write_text(text, encoding="utf-8")
    shutil.rmtree(here, ignore_errors=True)
    return {"agent": name, "task": task_name, "run": run, "ok": failure is None, "failure": failure, "seconds": round(seconds, 1), **report}


def refused(row):
    """Le service a refusé (clé, solde) : cela ne dit rien de l'agent."""
    return bool(re.search(r"\b40[12]\b", str(row.get("error") or ""))) and row["stop"] != "crash"


def self_test():
    """La solution de référence réussit, un dossier laissé tel quel échoue."""
    def one(name):
        with tempfile.TemporaryDirectory(prefix="agion-tache-", ignore_cleanup_errors=True) as folder:
            task, workspace = TASKS[name], pathlib.Path(folder)
            task.setup(workspace)
            untouched = judge(task, workspace)
            task.solve(workspace)
            return name, untouched, judge(task, workspace)

    bad = 0
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        for name, untouched, solved in pool.map(one, TASKS):
            problem = "réussie sans rien faire" if untouched is None else solved and f"solution refusée : {solved}"
            bad += bool(problem)
            print(f"{'KO' if problem else 'ok'}  {name}" + (f"  {problem}" if problem else ""))
    assert refused({"stop": "error", "error": "le serveur a répondu 402 : solde"}) and not refused({"stop": "answer", "error": None})
    print(f"{len(TASKS)} tâches, {bad} problème(s)")
    return bad


def interval(wins, total):
    """Intervalle de Wilson à 95 % : ce que le hasard permet de conclure."""
    z, p = 1.96, wins / total
    middle, half = p + z * z / (2 * total), z * math.sqrt(p * (1 - p) / total + z * z / (4 * total * total))
    return round(100 * (middle - half) / (1 + z * z / total)), round(100 * (middle + half) / (1 + z * z / total))


def table(rows):
    agents = list(dict.fromkeys(row["agent"] for row in rows))
    lines = ["| Agent | Réussies | Intervalle à 95 % | Étapes | Tokens lus (dont cache) | Tokens écrits | Erreurs d'outils | Durée |", "|---|---|---|---|---|---|---|---|"]
    for agent in agents:
        mine = [row for row in rows if row["agent"] == agent]
        mean = lambda key: statistics.mean(row.get(key) or 0 for row in mine)
        wins = sum(row["ok"] for row in mine)
        low, high = interval(wins, len(mine))
        share = 100 * mean("cached") / mean("prompt") if mean("prompt") else 0
        lines.append(f"| {agent} | {wins} / {len(mine)} | {low} à {high} % | {mean('steps'):.1f} | {mean('prompt') / 1000:.1f} k ({share:.0f} %) "
                     f"| {mean('output') / 1000:.1f} k | {mean('tool_errors'):.1f} | {statistics.median(row['seconds'] for row in mine):.0f} s |")
    lines += ["", "Moyennes par tâche ; durée médiane.", "", "| Tâche | " + " | ".join(agents) + " |", "|---|" + "---|" * len(agents)]
    for name in dict.fromkeys(row["task"] for row in rows):
        cells = [[row for row in rows if row["task"] == name and row["agent"] == agent] for agent in agents]
        lines.append(f"| `{name}` | " + " | ".join(f"{sum(r['ok'] for r in cell)} / {len(cell)}" for cell in cells) + " |")
    return "\n".join(lines)


def main():
    opts = options()
    if opts.self_test:
        sys.exit(1 if self_test() else 0)
    profile = profile_of(opts) if {"agion", "pi"} & set(opts.agents) else None
    makers = {"agion": lambda: Agion(opts, profile), "pi": lambda: Pi(opts, profile)}
    agents = {}
    for spec in opts.agents:
        name, _, template = spec.partition("=")
        agents[name] = Command(template) if template else makers[name]()
    names = [name for name in TASKS if any(part in name for part in opts.filter.split(",")) and (not opts.hard or hasattr(TASKS[name], "hard"))]
    root = pathlib.Path(tempfile.mkdtemp(prefix="agion-compare-"))
    # Les agents alternent : une lenteur du service les touche tous pareil.
    jobs = [(name, agents[name], task, run) for run in range(opts.runs) for task in names for name in agents]
    rows, lost = [], 0
    try:
        with concurrent.futures.ThreadPoolExecutor(opts.jobs) as pool:
            waiting = [pool.submit(attempt, root, name, agent, task, run, opts.timeout, opts.out) for name, agent, task, run in jobs]
            for done in concurrent.futures.as_completed(waiting):
                if done.cancelled():
                    continue
                row = done.result()
                if refused(row):
                    lost += 1
                    print(f"--  {row['agent']:<8} {row['task']:<20} non compté : {str(row['error'])[:200]}", flush=True)
                    for other in waiting:
                        other.cancel()
                    continue
                rows.append(row)
                print(f"{'ok' if row['ok'] else 'KO'}  {row['agent']:<8} {row['task']:<20} {row['seconds']:>6} s  {row.get('steps', '?')} étapes  {row['stop']}"
                      + ("" if row["ok"] else f"\n      {row['failure']}"), flush=True)
    finally:
        shutil.rmtree(root, ignore_errors=True)
    if lost:
        print(f"\nArrêt : le service refuse les demandes. {len(jobs) - len(rows)} passages sur {len(jobs)} manquent.")
    if not rows:
        sys.exit(1)
    rows.sort(key=lambda row: (names.index(row["task"]), row["run"], list(agents).index(row["agent"])))
    text = (f"Modèle : `{profile['model']}`, effort {profile['effort']}. " if profile else "") + f"{len(names)} tâches, {opts.runs} passage(s).\n\n{table(rows)}\n"
    print("\n" + text)
    if opts.out:
        opts.out.mkdir(parents=True, exist_ok=True)
        (opts.out / "resultats.jsonl").write_text("".join(json.dumps(row, ensure_ascii=False) + "\n" for row in rows), encoding="utf-8")
        (opts.out / "tableau.md").write_text(text, encoding="utf-8")


if __name__ == "__main__":
    main()
