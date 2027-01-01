"""Note les réponses d'un passage de SWE-Atlas-QnA-AA avec le juge et la règle d'Artificial Analysis.

    uv run --with pyarrow --with pyyaml python -I grade.py PASSAGE test.parquet rubric_evaluation_config.yaml CLE [--budget 15] [--only qa-...]

- La clé OpenAI est lue dans un fichier, jamais affichée.
- La majorité de 5 votes est acquise dès 3 votes identiques : les suivants ne pourraient rien changer, ils ne sont pas demandés.
- Chaque vote va dans votes.jsonl : relancer reprend où on en était. Le plafond arrête avant de le dépasser.
Écrit aussi reponses/*.md, notes.csv (un critère par ligne) et notes.md.
"""
import argparse
import collections
import concurrent.futures
import csv
import hashlib
import json
import pathlib
import re
import threading
import time
import urllib.error
import urllib.request

import pyarrow.parquet
import yaml

parser = argparse.ArgumentParser()
for name in ("run", "source", "config", "key"):
    parser.add_argument(name, type=pathlib.Path)
parser.add_argument("--budget", type=float, default=15)
parser.add_argument("--only", nargs="+")
parser.add_argument("--prices", type=float, nargs=3, required=True, metavar=("ENTREE", "CACHE", "SORTIE"), help="$ par million de tokens")
parser.add_argument("--parallel", type=int, default=40)
args = parser.parse_args()
JUDGE = yaml.safe_load(args.config.read_text())["evaluators"]["rubrics_evaluator"]
KEY, LOG, LOCK = args.key.read_text().strip(), args.run / "votes.jsonl", threading.Lock()
NEEDED = JUDGE["votes_per_criterion"] // 2 + 1
votes, spent, stopped = collections.defaultdict(list), 0.0, threading.Event()


def answer_of(folder):
    """La réponse finale de l'essai, et le jour où elle a été écrite."""
    output = folder / "agent/sortie.txt"
    lines = output.read_text("utf-8", "replace").splitlines() if output.is_file() else []
    line = next((row for row in reversed(lines) if row.startswith("RESULT ")), None)
    result = json.loads((folder / "result.json").read_text())
    return ((json.loads(line[7:]).get("answer") or "") if line else "").strip(), (result.get("agent_execution") or result)["finished_at"][:10]


def cost_of(usage):
    cached = (usage.get("prompt_tokens_details") or {}).get("cached_tokens") or 0
    return ((usage["prompt_tokens"] - cached) * args.prices[0] + cached * args.prices[1] + usage["completion_tokens"] * args.prices[2]) / 1e6


def ask(prompt):
    """Une demande au juge : (réponse JSON valide ou None, coût, attendre avant de refaire)."""
    body = {"model": JUDGE["model_id"].split("/")[-1], "reasoning_effort": JUDGE["reasoning_effort"], "max_completion_tokens": JUDGE["max_completion_tokens"],
            "response_format": JUDGE["response_format"], "messages": [{"role": "system", "content": JUDGE["system_prompt"]}, {"role": "user", "content": prompt}]}
    request = urllib.request.Request("https://api.openai.com/v1/chat/completions", json.dumps(body).encode(), {"Authorization": f"Bearer {KEY}", "Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(request, timeout=600) as reply:
            data = json.load(reply)
    except urllib.error.HTTPError as error:
        detail = error.read().decode("utf-8", "replace")
        if error.code in (400, 401, 403, 404) or "insufficient_quota" in detail:
            stopped.set()
            print("arrêt :", error.code, re.sub(r"sk-[\w-]+", "***", detail)[:300], flush=True)
        return None, 0.0
    except (OSError, ValueError):
        return None, 0.0
    try:
        verdict = json.loads(data["choices"][0]["message"]["content"])
        assert data["choices"][0]["finish_reason"] == "stop" and verdict["verdict"] in ("YES", "NO")
    except (ValueError, KeyError, TypeError, AssertionError):
        verdict = None
    return verdict, cost_of(data["usage"])


def decided(key):
    count = collections.Counter(votes[key])
    return next((verdict for verdict, times in count.items() if times >= NEEDED), None)


def grade(key, prompt):
    global spent
    failures = 0
    while not decided(key) and failures <= JUDGE["max_retries"] and not stopped.is_set():
        if spent >= args.budget:
            stopped.set()
            print(f"plafond de {args.budget} $ atteint", flush=True)
            return
        verdict, cost = ask(prompt)
        with LOCK:
            spent += cost
            with LOG.open("a") as log:
                log.write(json.dumps({"key": key, "cost": cost, **(verdict or {"verdict": None})}, ensure_ascii=False) + "\n")
            if verdict:
                votes[key].append(verdict["verdict"])
        if not verdict:
            failures += 1
            time.sleep(min(60, 2 ** failures))


rows = {f"qa-{row['task_id']}": row for row in pyarrow.parquet.read_table(args.source).to_pylist()}
trials = {path.parent.name: path.parent for path in sorted(args.run.glob("jobs/*/qa-*__*/result.json"))}
if args.only:
    trials = {name: folder for name, folder in trials.items() if name.split("__")[0] in args.only}
for line in LOG.read_text().splitlines() if LOG.exists() else []:
    vote = json.loads(line)
    spent += vote["cost"]
    if vote["verdict"]:
        votes[vote["key"]].append(vote["verdict"])
(args.run / "reponses").mkdir(exist_ok=True)
criteria, work = [], []
for trial, folder in trials.items():
    name = trial.split("__")[0]
    answer, day = answer_of(folder)
    (args.run / "reponses" / f"{trial}.md").write_text(answer + "\n", encoding="utf-8")
    items = rows[name]["rubric"]
    for item in json.loads(items) if isinstance(items, str) else items:
        title = re.sub(r"^\s*\d+(\.\d+)*\s*:\s*", "", item["title"])
        prompt = JUDGE["user_prompt_template"].format(problem_statement=rows[name]["prompt"], model_answer=answer, answer_date=day, title=json.dumps(title, ensure_ascii=False))
        # Une autre réponse au même critère ne reprend pas les anciens votes.
        key = f"{name}/{item['id']}/{hashlib.sha256(prompt.encode()).hexdigest()[:12]}"
        negative = "negative" in str(item.get("type") or (item.get("annotations") or {}).get("type") or "")
        criteria.append((trial, title, negative, key, bool(answer)))
        if answer:
            work.append((key, prompt))
with concurrent.futures.ThreadPoolExecutor(args.parallel) as pool:
    for done in [pool.submit(grade, *item) for item in work]:
        done.result()

by_task, table = collections.defaultdict(list), []
for trial, title, negative, key, answered in criteria:
    name = trial.split("__")[0]
    verdict = decided(key)
    # Sans réponse, rien n'est montré : tout critère est manqué.
    met = False if not answered else None if verdict is None else (verdict == "NO") == negative
    by_task[trial].append(met)
    table.append((name, rows[name]["category"], rows[name]["language"], title, "négatif" if negative else "positif", "/".join(votes[key]), "" if met is None else int(met), trial))
with (args.run / "notes.csv").open("w", newline="", encoding="utf-8") as file:
    csv.writer(file).writerows([("tâche", "catégorie", "langage", "critère", "sens", "votes", "rempli", "essai"), *table])
scored = {name: all(marks) for name, marks in by_task.items() if None not in marks}
marks = [mark for name in scored for mark in by_task[name]]
groups = collections.defaultdict(list)
for name, resolved in scored.items():
    groups[rows[name.split("__")[0]]["category"]].append(resolved)
    groups[rows[name.split("__")[0]]["repository_url"]].append(resolved)
out = [f"# {args.run.name}", f"{sum(scored.values())} réponses résolues sur {len(scored)} notées ({100 * sum(scored.values()) / max(1, len(scored)):.1f} %), {len(by_task) - len(scored)} sans note complète. "
       f"{sum(marks)} critères remplis sur {len(marks)} ({100 * sum(marks) / max(1, len(marks)):.1f} %). Notation : {spent:.2f} $.",
       "| Groupe | Résolues |\n|---|---|\n" + "\n".join(f"| {name} | {sum(group)}/{len(group)} |" for name, group in sorted(groups.items())), "## Critères manqués"]
for name in sorted(scored, key=lambda name: by_task[name].count(False)):
    if not scored[name]:
        out.append(f"### {name} ({by_task[name].count(True)}/{len(by_task[name])})\n" + "\n".join(f"- {row[3]}" for row in table if row[7] == name and row[6] == 0))
(args.run / "notes.md").write_text("\n\n".join(out) + "\n", encoding="utf-8")
print(out[1])
if len(scored) < len(by_task):
    raise SystemExit("notation incomplète : relancer la reprend")
