"""Reprend un passage raté de `prototype-keys` juste avant sa réponse finale, avec deux programmes qui ne diffèrent que par une consigne.

    python evals/compare/replay.py --trace DOSSIER/traces/agion-prototype-keys-1 --sans BIN --avec BIN --runs 10 --out DOSSIER [--prices ...] [--budget ...] [--dry-run]

Les autres options sont celles de compare.py. La même commande reprend après un arrêt. --dry-run : un faux service, rien n'est dépensé.
"""
import argparse
import http.server
import json
import pathlib
import re
import subprocess
import sys
import tempfile
import threading

import compare
from tasks import TASKS

START = TASKS["prototype-keys"]


class Reprise(START):
    __doc__ = START.__doc__
    trace = None

    @classmethod
    def setup(cls, ws):
        super().setup(ws)
        # Le .patch a pu être pris après le jugement : ses tests seraient alors ceux des mainteneurs. Ceux de l'agent se refont en rejouant ses commandes.
        subprocess.run(["git", "apply", "--binary", "--exclude=spec/*", str(cls.trace.with_suffix(".patch"))], cwd=ws, check=True)
        compare.long.app.run(["npm", "run", "build"], ws)  # `dist` n'est pas dans le .patch.
        raw = cls.trace.with_suffix(".json").read_text(encoding="utf-8")
        old = re.search(r"Espace de travail : (/.+?)/travail ", raw)[1]
        session = json.loads(raw.replace(old, str(ws.parent)))
        for message in session["messages"]:
            for call in message.get("tool_calls") or []:
                command = json.loads(call["function"]["arguments"]).get("command", "")
                if re.search(r"cat > spec/|Path\('spec/", command):
                    subprocess.run(command, shell=True, cwd=ws, capture_output=True, timeout=300)
        told = [message["content"] for message in session["messages"] if message["role"] == "tool"]
        state = subprocess.run("git status --short && git diff --stat", shell=True, cwd=ws, capture_output=True, text=True).stdout
        assert json.loads(told[-1])["result"]["stdout"].strip() == state.strip(), f"le dossier n'est pas celui de la fin du passage :\n{state}"
        last = session["messages"].pop()
        assert last["role"] == "assistant" and not last.get("tool_calls") and session["messages"][-1]["role"] == "tool", "la trace ne finit pas par une réponse"
        session["usage"] = dict.fromkeys(session["usage"], 0)  # Ne compter que la reprise.
        (ws.parent / "agent/trace.json").write_text(json.dumps(session, ensure_ascii=False), encoding="utf-8")


def attempt(root, opts, profile, arm, run, out):
    """Le même dossier de travail pour toutes les reprises : son chemin est dans la conversation."""
    opts.agion_bin = opts.arms[arm]
    return {**compare.attempt(root, "agion", compare.Agion(opts, profile), "reprise", 0, opts.timeout, out), "arm": arm, "run": run}


def same(opts, profile):
    """Les premières demandes des deux programmes : identiques, une fois la consigne retirée."""
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), compare.FakeService)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    asked = {}
    with tempfile.TemporaryDirectory(prefix="agion-reprise-") as folder:
        for arm in opts.arms:
            profile["key"] = "essai"
            profile["config"]["model"]["profiles"][0]["base_url"] = profile["base_url"] = f"http://127.0.0.1:{server.server_port}/{arm}/v1"
            row = attempt(pathlib.Path(folder).resolve() / "banc", opts, profile, arm, 0, None)
            assert row["stop"] == "answer" and row["answer"] == "fait", row
            print(f"{arm} : {len(compare.FakeService.seen[arm])} demande(s), {row['seconds']} s, jugement : {row['failure']}", flush=True)
            asked[arm] = [body for body, _ in compare.FakeService.seen[arm]]
    server.shutdown()
    sans, avec = asked["sans"], asked["avec"]
    assert len(sans) == len(avec) == 1, "une seule demande attendue"
    before, after = (body[0]["messages"][0].pop("content").splitlines() for body in (sans, avec))
    added = [line for line in after if line not in before]
    assert [line for line in after if line not in added] == before, "les consignes diffèrent ailleurs"
    assert sans == avec, "les demandes diffèrent hors des consignes"
    print(f"{len(sans[0]['messages'])} messages, {len(sans[0].get('tools', []))} outils, {len(json.dumps(sans[0]))} caractères : identiques. Seul ajout :\n" + "\n".join(added))


def main():
    p = argparse.ArgumentParser(add_help=False)
    p.add_argument("--trace", type=pathlib.Path, required=True)
    p.add_argument("--sans", type=pathlib.Path, required=True)
    p.add_argument("--avec", type=pathlib.Path, required=True)
    mine, rest = p.parse_known_args()
    sys.argv = [sys.argv[0], "--long", "--agents", "agion", "--conditions", "sandbox", "fetch", "approvals", "--filter", "prototype-keys", *rest]
    opts = compare.options()
    Reprise.trace, opts.arms = mine.trace.resolve(), {"sans": mine.sans.resolve(), "avec": mine.avec.resolve()}
    TASKS["reprise"] = Reprise
    profile = compare.profile_of(opts)
    if opts.dry_run:
        return same(opts, profile)
    compare.only_model(profile)
    opts.out.mkdir(parents=True, exist_ok=True)
    kept, root = opts.out / "resultats.jsonl", compare.lasting(opts)
    rows = [json.loads(line) for line in kept.read_text(encoding="utf-8").splitlines()] if kept.exists() else []
    done = {(row["arm"], row["run"]) for row in rows if not row.get("void")}
    # Un ordre fixe, qui alterne : un passage interrompu est toujours le premier qui manque.
    for arm, run in [(arm, run) for run in range(opts.runs) for arm in (("sans", "avec") if run % 2 == 0 else ("avec", "sans"))]:
        if (arm, run) in done:
            continue
        spent = sum(row.get("usd", 0) for row in rows)
        if opts.budget and rows and spent + max(row["usd"] for row in rows) >= opts.budget:
            sys.exit(f"Arrêt au plafond : {spent:.3f} $ sur {opts.budget} $.")
        row = attempt(root, opts, profile, arm, run, opts.out / f"{arm}-{run}")
        if row.get("paused") or compare.refused(row):
            sys.exit(f"Arrêt : {str(row['error'])[:200]}. La même commande reprend ici.")
        if opts.prices:
            row["usd"] = compare.cost(row, opts.prices, max((other["usd"] for other in rows), default=0))
        rows.append(row)
        with kept.open("a", encoding="utf-8") as file:
            file.write(json.dumps(row, ensure_ascii=False) + "\n")
        print(f"{arm} {run} : {row['stop']}, {row['seconds']} s, {row.get('usd', 0):.4f} $, tests des mainteneurs {'ok' if row['ok'] else 'KO'}{', non compté : ' + row['void'] if row.get('void') else ''}", flush=True)


if __name__ == "__main__":
    main()
