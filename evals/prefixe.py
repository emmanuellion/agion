#!/usr/bin/env python3
"""Cache par requête, d'après la trace de ds4-server (--trace).

Pour chaque requête : tokens du prompt et tokens repris du cache (compteurs du
serveur), puis préfixe commun avec la requête précédente, calculé sur le
prompt dans l'ordre du gabarit (système, outils, messages). « estimé » est le compte
de tokens que fait Agion (caractères / 3).

Usage : python3 evals/prefixe.py trace.txt
"""
import json
import re
import sys


def parts(body):
    system = body["messages"][0]["content"]
    tools = json.dumps(body.get("tools"), ensure_ascii=False)
    rest = "\n".join(json.dumps(m, ensure_ascii=False, sort_keys=True) for m in body["messages"][1:])
    return system, tools, rest


def compare(before, after):
    for name, a, b in zip(("système", "outils", "messages"), before, after):
        if a != b and not (name == "messages" and b.startswith(a)):
            n = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
            return f"{name}, car. {n}/{len(a)}"
    return "aucune"


def main(path):
    text = open(path, encoding="utf-8", errors="replace").read()
    blocks = re.split(r"^===== request \d+ (.*?) =====$", text, flags=re.M)[1:]
    previous, total, hit = None, 0, 0
    print(f"{'#':>3} {'heure':8} {'prompt':>7} {'cache':>7} {'%':>4} {'source':18} {'fin':10} {'estimé':>6} rupture du préfixe")
    for index, (stamp, block) in enumerate(zip(blocks[::2], blocks[1::2]), 1):
        def field(name, default="-"):
            found = re.search(rf"^{name}: (.*)$", block, flags=re.M)
            return found.group(1) if found else default
        # The body sits on the line after its title; strict=False keeps raw newlines readable.
        start = block.index("--- raw request json ---") + len("--- raw request json ---")
        body, _ = json.JSONDecoder(strict=False).raw_decode(block[start:].lstrip())
        now = parts(body)
        prompt, cached = int(field("effective_prompt_tokens", "0")), int(field("cached_tokens", "0"))
        total, hit = total + prompt, hit + cached
        # Agion's own estimate (context.rs, estimate_text_tokens).
        estimate = len(json.dumps({"messages": body["messages"], "tools": body.get("tools", [])},
                                  ensure_ascii=False, separators=(",", ":"))) // 3 + 8
        where = compare(previous, now) if previous else "première requête"
        print(f"{index:>3} {stamp[11:19]:8} {prompt:>7} {cached:>7} {100 * cached // max(prompt, 1):>3}% "
              f"{field('cache_source'):18} {field('finish'):10} {estimate:>6} {where}")
        previous = now
    print(f"\nTotal : {hit}/{total} tokens repris du cache ({100 * hit / max(total, 1):.1f} %)")


if __name__ == "__main__":
    main(sys.argv[1])
