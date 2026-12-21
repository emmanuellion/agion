#!/usr/bin/env python3
"""Mesure de référence : chaque tâche N fois, puis pass^N (réussie à tous les passages).

Usage : python3 evals/pass5.py --url http://127.0.0.1:8001/v1 --model mistral-5-nano [--runs 5] [--out dossier]
"""
import argparse
import collections
import os
import pathlib
import re
import subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
CONFIG = pathlib.Path.home() / "Library/Application Support/com.agion.app/config.json"
args = argparse.ArgumentParser()
args.add_argument("--url", default="http://127.0.0.1:1/v1")
args.add_argument("--model", default="")
args.add_argument("--profile", help="profil de la config de l'app, utilisé comme dans l'app")
args.add_argument("--tasks", nargs="+", default=["tasks.json", "taches-longues.json"])
args.add_argument("--runs", type=int, default=5)
args.add_argument("--out", default=str(ROOT / "evals/results/pass5/logs"))
args.add_argument("--filter")
args = args.parse_args()
out = pathlib.Path(args.out)
out.mkdir(parents=True, exist_ok=True)

wins, rows = collections.Counter(), collections.defaultdict(list)
stops = collections.Counter()
for run in range(1, args.runs + 1):
    for tasks in args.tasks:
        command = [str(ROOT / "src-tauri/target/release/agion-eval"), "--base-url", args.url, "--model", args.model,
                   "--tasks", str(ROOT / "evals" / tasks)]
        if args.filter:
            command += ["--filter", args.filter]
        # The user's tools and effort, automatic answer length; a small window only
        # for the long tasks, so that they reach compaction.
        env = {**os.environ, "AGION_EVAL_USER_CONFIG": str(CONFIG), "AGION_EVAL_MAX_TOKENS": "0",
               "AGION_EVAL_CTX": "65536" if tasks == "tasks.json" else "16384"}
        if args.profile:
            env["AGION_EVAL_PROFILE"] = args.profile
            # The profile's own window, except for the long tasks.
            if tasks == "tasks.json":
                env.pop("AGION_EVAL_CTX")
        text = subprocess.run(command, capture_output=True, text=True, env=env).stdout
        (out / f"{tasks[:-5]}-{run}.log").write_text(text)
        print(f"passage {run}, {tasks} :", " ".join(re.findall(r"^(PASS|FAIL|SKIP)", text, flags=re.M)), flush=True)
        wins.update(re.findall(r"^PASS (\S+)", text, flags=re.M))
        for name, steps, tokens, prompt, cached, compactions, stop in re.findall(
                r'^METRICS (\S+) steps=(\d+) tokens=(\d+) prompt=(\d+) cached=(\d+) compactions=(\d+) stop="(.*?)" tools', text, flags=re.M):
            rows[name].append(tuple(map(int, (steps, tokens, prompt, cached, compactions))))
            stops[stop] += 1

print("| Tâche | Réussies | Étapes | Tokens | Cache | Compactions | Durée |\n|---|---|---|---|---|---|---|")
times = collections.defaultdict(list)
for log in out.glob("*.log"):
    for name, ms in re.findall(r"^(?:PASS|FAIL) (\S+) \((\d+) ms\)", log.read_text(), flags=re.M):
        times[name].append(int(ms) / 1000)
for name, runs in rows.items():
    steps, tokens, prompt, cached, compactions = (sum(column) for column in zip(*runs))
    n = len(runs)
    print(f"| `{name}` | {wins[name]}/{args.runs} | {steps / n:.1f} | {tokens // n} | {100 * cached / max(prompt, 1):.0f} % | {compactions / n:.1f} | {sum(times[name]) / max(len(times[name]), 1):.0f} s |")
print(f"\npass^{args.runs} : {sum(wins[name] == args.runs for name in rows)}/{len(rows)} tâches")
print("Causes de fin :", dict(stops))
