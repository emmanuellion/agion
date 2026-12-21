#!/usr/bin/env python3
"""Fins de run et causes journalisées, d'après les données réelles d'Agion (lecture seule).

N'affiche aucun contenu de conversation. Usage : python3 evals/fins_de_run.py
"""
import collections
import json
import pathlib

DATA = pathlib.Path.home() / "Library/Application Support/com.agion.app"


def ending(last):
    text = (last.get("content") or "").strip()
    if last["role"] != "assistant":
        return f"ANORMALE : finit sur un message {last['role']}"
    if "[TOOL_CALLS]" in text:
        return "ANORMALE : appel d'outil écrit en texte"
    if last.get("tool_calls"):
        return "ANORMALE : appel sans résultat"
    if not text:
        return f"ANORMALE : réflexion seule ({len(last.get('reasoning_content') or '')} car.)"
    return "normale"


count = collections.Counter()
for path in sorted((DATA / "sessions").glob("*.json")):
    messages = json.loads(path.read_text())["messages"]
    starts = [i for i, m in enumerate(messages) if m["role"] == "user"] + [len(messages)]
    for start, stop in zip(starts, starts[1:]):
        kind = ending(messages[stop - 1])
        steps = sum(m["role"] == "assistant" for m in messages[start:stop])
        count[kind.split(" :")[0]] += 1
        print(f"{path.name[:8]} messages {start:>2}-{stop - 1:<2} étapes {steps:>2}  {kind}")
print("\nFins de run :", dict(count))

kinds, causes = collections.Counter(), 0
for line in (DATA / "audit.jsonl").read_text().splitlines():
    entry = json.loads(line)
    kinds[entry["kind"]] += 1
    causes += any(key in entry for key in ("finish_reason", "stop", "reason", "steps"))
print("Journal d'audit :", dict(kinds), "; lignes donnant une cause de fin :", causes)
