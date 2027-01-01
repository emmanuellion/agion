"""Mène un passage jusqu'au bout, quoi qu'il arrive au service ou à la connexion.

Quand le service ne répond plus (crédit épuisé, clé refusée, réseau coupé), il arrête Harbor
au lieu de laisser les essais échouer un à un, attend que le service revienne, écarte les seuls
essais que la panne a touchés, et reprend. Les essais finis ne sont jamais refaits.

    supervise.py DOSSIER_DU_PASSAGE PLAFOND -- harbor run ...

Il s'arrête sans rien perdre à SIGTERM et au plafond de dépense : run.sh reprend sous le même nom.
"""
import collections
import json
import os
import pathlib
import shutil
import signal
import subprocess
import sys
import time
import urllib.error
import urllib.request

from report import NOT_AGION, read_trial

RUN, BUDGET, FIRST = pathlib.Path(sys.argv[1]), float(sys.argv[2]), sys.argv[4:]
JOB, LOG = RUN / "jobs" / RUN.name, RUN / "calls.jsonl"
METER = f"http://{os.environ.get('METER_HOST', '172.17.0.1')}:{os.environ['METER_PORT']}/{os.environ['METER_TOKEN']}/sonde/v1/chat/completions"
WAIT = int(os.environ.get("WAIT", "600"))  # Entre deux essais du service en panne.
ROUNDS = 3  # Un essai qui échoue autant de fois hors de la faute d'Agion garde son résultat.
harbor = None


def say(text):
    print(time.strftime("%Y-%m-%d %H:%M:%S"), text, flush=True)
    (RUN / "etat").write_text(time.strftime("%Y-%m-%d %H:%M ") + text + "\n")


def read_calls():
    rows = []
    for line in LOG.read_text().splitlines() if LOG.exists() else []:
        try:
            rows.append(json.loads(line))
        except ValueError:
            continue  # Une ligne en cours d'écriture, ou coupée par un arrêt du serveur.
    return [row for row in rows if row["trial"] != "sonde"]


def spent(rows):
    return sum(row.get("cost") or 0 for row in rows)


def failed(row):
    return bool(row.get("error")) and row.get("status") not in (400, 413, 422)


def is_down(rows):
    refused = [row.get("status") in (401, 402, 403) for row in rows[-3:]]
    return (len(refused) == 3 and all(refused)) or (len(rows) >= 6 and all(failed(row) for row in rows[-6:]))


def answers():
    body = json.dumps({"messages": [{"role": "user", "content": "Réponds : ok"}], "max_tokens": 16}).encode()
    try:
        with urllib.request.urlopen(urllib.request.Request(METER, body, {"Content-Type": "application/json"}), timeout=120) as answer:
            return "choices" in json.load(answer)
    except (OSError, ValueError) as error:
        say(f"le service ne répond pas ({error}), nouvel essai dans {WAIT // 60} min")
        return False


def stop():
    """Arrête Harbor, puis les conteneurs qu'il laisserait."""
    if harbor and harbor.poll() is None:
        os.killpg(harbor.pid, signal.SIGTERM)
        try:
            harbor.wait(60)
        except subprocess.TimeoutExpired:
            os.killpg(harbor.pid, signal.SIGKILL)
            harbor.wait()
    for folder in JOB.glob("*__*"):
        label = f"label=com.docker.compose.project={folder.name.lower()}__env"
        # Docker n'a qu'une trentaine de réseaux : laissés là, ils empêcheraient les essais suivants de démarrer.
        for listing, removal in ((["ps", "-aq"], ["rm", "-f"]), (["network", "ls", "-q"], ["network", "rm"])):
            found = subprocess.run(["docker", *listing, "--filter", label], capture_output=True, text=True).stdout.split()
            if found:
                subprocess.run(["docker", *removal, *found], capture_output=True)


def stop_orphan():
    """Arrête le Harbor d'un superviseur tué net : deux à la fois se marcheraient dessus."""
    try:
        pid = int((RUN / "harbor.pid").read_text())
        if str(RUN) in pathlib.Path(f"/proc/{pid}/cmdline").read_text():
            os.killpg(pid, signal.SIGTERM)
            for _ in range(60):
                time.sleep(1)
                os.kill(pid, 0)
            os.killpg(pid, signal.SIGKILL)
    except (OSError, ValueError):
        pass  # Déjà arrêté.
    stop()


def set_aside(rows):
    """Écarte, sans les détruire, les essais à refaire. Rend leur nombre."""
    calls, rounds, count = collections.defaultdict(list), collections.Counter(), 0
    for row in rows:
        calls[row["trial"]].append(row)
    away = RUN / "ecartes"
    for old in away.glob("*__*"):
        rounds[old.name.split("__")[0]] += 1
    for path in JOB.glob("*__*/result.json"):
        try:
            cause = read_trial(path.parent, calls[path.parent.name])[0]["cause"]
        except (ValueError, KeyError):
            cause = "résultat illisible"
        lost_to_service = cause in ("service du modèle", "budget atteint", "résultat illisible")
        if lost_to_service or (cause in NOT_AGION and rounds[path.parent.name.split("__")[0]] < ROUNDS):
            away.mkdir(exist_ok=True)
            shutil.move(path.parent, away / path.parent.name)
            count += 1
    return count


def quit_cleanly(*_):
    say("arrêté à la demande ; run.sh reprendra ici")
    stop()
    sys.exit(0)


def main():
    global harbor
    signal.signal(signal.SIGTERM, quit_cleanly)
    say("démarre")
    stop_orphan()
    stuck, best = 0, -1
    while True:
        if spent(read_calls()) >= BUDGET:
            say(f"plafond de {BUDGET:.0f} $ atteint ; relancer run.sh avec un BUDGET plus haut pour continuer")
            return
        while not answers():
            time.sleep(WAIT)
        set_aside(read_calls())
        seen = len(read_calls())
        command = [FIRST[0], "job", "resume", "-p", str(JOB)] if (JOB / "config.json").exists() else FIRST
        with (RUN / "harbor.log").open("a") as log:
            harbor = subprocess.Popen(command, stdout=log, stderr=log, stdin=subprocess.DEVNULL, start_new_session=True)
        (RUN / "harbor.pid").write_text(str(harbor.pid))
        say("en cours")
        paused = False
        while harbor.poll() is None:
            time.sleep(5)
            rows = read_calls()
            if is_down(rows[seen:]) or spent(rows) >= BUDGET:
                say("pause : le service refuse les appels, ou le plafond est atteint")
                stop()
                paused = True
        redo = set_aside(read_calls())
        done = len(list(JOB.glob("*__*/result.json")))
        if not paused and not redo and harbor.returncode == 0:
            say(f"FINI : {done} essais")
            return
        stuck, best = (0, done) if done > best else (stuck + 1, best)
        if stuck >= 5:
            say(f"bloqué à {done} essais après 5 reprises sans progrès : voir harbor.log")
            return
        say(f"{done} essais gardés, {redo} à refaire")


main()
