#!/usr/bin/env python3
"""Parcours complets d'Agion, du clic à la requête reçue par le model.

Lance le vrai `agion-server` sur un dossier de données neuf, face à un faux
service de model qui note chaque requête. Rien ne sort de l'ordinateur et rien
n'est dépensé. Chaque cas a son serveur, son dossier et ses ports : ils tournent
en même temps.

    python3 evals/parcours/parcours.py --serveur chemin/agion-server --sortie dossier
    diff -r dossier-avant dossier-apres     # consignes, outils et requêtes

Les identifiants, dates et chemins sont remplacés : deux passages d'un même code
donnent les mêmes fichiers.
"""
import argparse, json, os, re, shutil, signal, socket, subprocess, sys, tempfile, threading, time
import traceback, urllib.error, urllib.request
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


def port_libre():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def texte(mots):
    return [{"content": mots}], "stop"


def appel(nom, **arguments):
    return [{"tool_calls": [{"index": 0, "id": "call_0", "type": "function",
             "function": {"name": nom, "arguments": json.dumps(arguments)}}]}], "tool_calls"


class Model:
    """Le faux service. `repond(numero, requete)` donne des morceaux et la fin ;
    un nombre parmi les morceaux est une attente en secondes."""

    def __init__(self, repond):
        self.requetes, self.repond, verrou = [], repond, threading.Lock()
        model = self

        class Accueil(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def do_GET(self):
                corps = json.dumps({"data": [{"id": "essai"}]}).encode()
                self.send_response(200)
                self.send_header("Content-Length", str(len(corps)))
                self.end_headers()
                self.wfile.write(corps)

            def do_POST(self):
                corps = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                with verrou:
                    numero = len(model.requetes)
                    model.requetes.append(corps)
                morceaux, fin = model.repond(numero, corps)
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Connection", "close")
                self.end_headers()
                try:
                    for morceau in morceaux:
                        if isinstance(morceau, (int, float)):
                            time.sleep(morceau)
                            continue
                        self.dit({"choices": [{"delta": morceau}]})
                    self.dit({"choices": [{"delta": {}, "finish_reason": fin}],
                              "usage": {"prompt_tokens": 100, "completion_tokens": 10}})
                    self.wfile.write(b"data: [DONE]\n\n")
                except OSError:
                    pass  # Agion a raccroché : arrêt demandé, ou processus tué.

            def dit(self, valeur):
                self.wfile.write(f"data: {json.dumps(valeur)}\n\n".encode())
                self.wfile.flush()

        self.serveur = ThreadingHTTPServer(("127.0.0.1", 0), Accueil)
        self.serveur.daemon_threads = True
        self.adresse = f"http://127.0.0.1:{self.serveur.server_port}/v1"
        threading.Thread(target=self.serveur.serve_forever, daemon=True).start()


class Agion:
    def __init__(self, programme, racine, model=None, reglages=None, nom="donnees"):
        self.programme, self.racine = programme, Path(racine)
        self.donnees, self.projet = self.racine / nom, self.racine / "projet"
        self.donnees.mkdir(parents=True, exist_ok=True)
        self.projet.mkdir(exist_ok=True)
        (self.racine / "maison").mkdir(exist_ok=True)
        if model and not (self.donnees / "config.json").exists():
            cfg = {"agent": {"workspace": str(self.projet), "max_steps": 20},
                   "model": {"provider": "api", "active_profile": "essai", "profiles": [{
                       "id": "essai", "name": "Essai", "base_url": model.adresse, "api_key": "x",
                       "model": "essai", "context_window": 128000}]}}
            for cle, valeur in (reglages or {}).items():
                cfg.setdefault(cle, {})
                cfg[cle] = {**cfg[cle], **valeur} if isinstance(valeur, dict) else valeur
            (self.donnees / "config.json").write_text(json.dumps(cfg))
        self.port, self.processus = port_libre(), None
        self.demarre()

    def demarre(self):
        debut = time.perf_counter()
        env = {"HOME": str(self.racine / "maison"), "PATH": "/usr/bin:/bin:/usr/sbin:/sbin",
               "TMPDIR": tempfile.gettempdir(), "LANG": "fr_FR.UTF-8"}
        self.processus = subprocess.Popen(
            [self.programme, "--port", str(self.port), "--donnees", str(self.donnees)],
            env=env, stdout=subprocess.DEVNULL, stderr=open(self.racine / "erreurs.txt", "a"))
        while True:
            try:
                self.cle = (self.donnees / "access.key").read_text().strip()
                self.demande("running_sessions")
                break
            except (OSError, urllib.error.URLError):
                if self.processus.poll() is not None or time.perf_counter() - debut > 30:
                    raise RuntimeError("Agion ne démarre pas : " + (self.racine / "erreurs.txt").read_text()[-500:])
                time.sleep(0.002)
        return time.perf_counter() - debut

    def brut(self, commande, **arguments):
        requete = urllib.request.Request(
            f"http://127.0.0.1:{self.port}/api/invoke/{commande}", json.dumps(arguments).encode(),
            {"Content-Type": "application/json", "x-agion-key": self.cle})
        with urllib.request.urlopen(requete, timeout=60) as reponse:
            return reponse.read()

    def demande(self, commande, **arguments):
        try:
            return json.loads(self.brut(commande, **arguments))
        except urllib.error.HTTPError as erreur:
            raise Refus(erreur.read().decode()) from None

    def conversation(self):
        return self.demande("create_session")["id"]

    def envoie(self, ou, mots):
        return self.demande("send_message", sessionId=ou, content=mots)

    def lit(self, ou):
        return self.demande("get_session", id=ou)

    def fin(self, ou):
        attend(lambda: ou not in self.demande("running_sessions"), "la réponse ne finit pas")
        return self.lit(ou)

    def ecoute(self):
        """Les évènements, comme l'interface les reçoit."""
        recus = []
        requete = urllib.request.Request(f"http://127.0.0.1:{self.port}/api/events", headers={"x-agion-key": self.cle})
        flux = urllib.request.urlopen(requete)

        def suit():
            try:
                for ligne in flux:
                    if ligne.strip():
                        recus.append(json.loads(ligne))
            except (OSError, ValueError):
                pass
        threading.Thread(target=suit, daemon=True).start()
        attend(lambda: recus, "pas d'évènements")
        return recus

    def tue(self, comment=signal.SIGKILL):
        if self.processus.poll() is None:
            self.processus.send_signal(comment)
            self.processus.wait(20)


class Refus(Exception):
    pass


def attend(vrai, sinon, secondes=20):
    limite = time.time() + secondes
    while time.time() < limite:
        trouve = vrai()
        if trouve:
            return trouve
        time.sleep(0.02)
    raise AssertionError(sinon)


def dits(session):
    return [(m["role"], m.get("content") or "") for m in session["messages"]]


def validation(evenements, deja=0):
    def cherche():
        demandes = [e["payload"] for e in evenements if (e.get("payload") or {}).get("type") == "approval_request"]
        return demandes[deja] if len(demandes) > deja else None
    return attend(cherche, "aucune validation demandée")


# --- Les cas ------------------------------------------------------------------

def envoi_et_validation(a, _):
    vu, ou = a.ecoute(), a.conversation()
    a.envoie(ou, "Crée le fichier bonjour.txt")
    a.demande("resolve_approval", callId=validation(vu)["call_id"], allow=True)
    a.fin(ou)
    assert (a.projet / "bonjour.txt").read_text() == "bonjour"
    a.envoie(ou, "Crée le fichier interdit.txt")
    a.demande("resolve_approval", callId=validation(vu, 1)["call_id"], allow=False)
    fini = a.fin(ou)
    assert not (a.projet / "interdit.txt").exists(), "refusé, et pourtant écrit"
    assert [r for r, _ in dits(fini)].count("user") == 2
    return {"roles": [r for r, _ in dits(fini)]}


def r_envoi(n, _):
    return [appel("write_file", path="bonjour.txt", content="bonjour"), texte("Fait."),
            appel("write_file", path="interdit.txt", content="non"), texte("D'accord.")][n]


def arret(a, model):
    ou = a.conversation()
    a.envoie(ou, "Raconte")
    attend(lambda: model.requetes, "aucune requête")
    time.sleep(0.6)
    a.demande("cancel_run", sessionId=ou)
    debut = time.time()
    coupe = a.fin(ou)
    assert time.time() - debut < 3, "l'arrêt traîne"
    a.envoie(ou, "Reprends")
    fini = a.fin(ou)
    assert dits(fini)[-1] == ("assistant", "Suite.")
    return {"garde": [r for r, _ in dits(coupe)], "texte_garde": "Il était" in json.dumps(coupe, ensure_ascii=False)}


def r_arret(n, _):
    return ([{"content": "Il était "}, 0.2, {"content": "une fois"}, 20], "stop") if n == 0 else texte("Suite.")


def message_pendant(a, model):
    ou = a.conversation()
    a.envoie(ou, "Regarde le dossier")
    attend(lambda: model.requetes, "aucune requête")
    attente = a.envoie(ou, "Et aussi le reste")
    fini = a.fin(ou)
    assert attente, "le message devait attendre"
    assert sum("Et aussi le reste" in t for _, t in dits(fini)) == 1
    assert "Et aussi le reste" in json.dumps(model.requetes[1], ensure_ascii=False)
    return {"roles": [r for r, _ in dits(fini)]}


def r_pendant(n, _):
    morceaux, fin = appel("list_dir", path=".")
    return ([0.5] + morceaux, fin) if n == 0 else texte("Tout est vu.")


def coupure(a, model):
    """kill -9 en pleine réponse : ce qui était fini revient."""
    ou = a.conversation()
    a.envoie(ou, "Regarde le dossier")
    attend(lambda: len(model.requetes) == 2, "pas de deuxième étape")
    a.envoie(ou, "Écrit pendant la réponse")
    time.sleep(0.2)
    a.tue()
    a.demarre()
    revenu = a.lit(ou)
    roles = [r for r, _ in dits(revenu)]
    assert roles[:3] == ["user", "assistant", "tool"], roles
    a.envoie(ou, "Continue")
    fini = a.fin(ou)
    assert dits(fini)[-1] == ("assistant", "Repris.")
    return {"roles": roles[:3], "message_en_attente_garde": "Écrit pendant la réponse" in json.dumps(revenu, ensure_ascii=False)}


def r_coupure(n, _):
    return [appel("list_dir", path="."), ([{"content": "Je "}, 20], "stop"), texte("Repris.")][min(n, 2)]


def compaction(a, model):
    ou = a.conversation()
    a.envoie(ou, "Début")
    a.fin(ou)
    a.tue(signal.SIGTERM)
    fichier = a.donnees / "sessions" / f"{ou}.json"
    session = json.loads(fichier.read_text())
    modele = session["messages"]
    for i in range(60):
        for m in modele[:2]:
            session["messages"].append({**m, "id": f"{i}-{m['role']}", "content": f"Échange {i}. " + "Un texte assez long pour peser. " * 60})
    session["messages"] = session["messages"][:-1] + [session["messages"][-1]]
    session["draft"] = None
    fichier.write_text(json.dumps(session))
    a.demarre()
    a.envoie(ou, "Entier")
    a.fin(ou)
    entier = len(json.dumps(model.requetes[-1]["messages"]))
    fait = a.demande("compact_session", sessionId=ou, model=a.demande("get_config")["model"])
    requetes = len(model.requetes)
    a.envoie(ou, "Après")
    fini = a.fin(ou)
    court = len(json.dumps(model.requetes[-1]["messages"]))
    assert requetes == 2, "la compaction sans model a écrit au model"
    assert len(fini["messages"]) == len(session["messages"]) + 4, "l'historique n'est plus entier"
    return {"avant": fait["before"], "apres": fait["after"], "caracteres_entier": entier, "caracteres_court": court}


def tache(a, _):
    ou = a.demande("run_task_now", task={"id": "t1", "name": "Matin", "prompt": "Fais le point", "approval": "auto_all"})
    fini = a.fin(ou)
    assert dits(fini)[-1] == ("assistant", "Point fait.")
    return {"titre": fini["title"]}


def gestion(a, _):
    ou = a.conversation()
    a.envoie(ou, "Un")
    a.fin(ou)
    a.envoie(ou, "Deux")
    a.fin(ou)
    a.demande("rename_session", id=ou, title="Nouveau nom")
    copie = a.demande("duplicate_session", id=ou, before=None)["id"]
    deux = [m["id"] for m in a.lit(ou)["messages"] if m["role"] == "user"][1]
    recule = a.demande("rewind_session", id=ou, messageId=deux)
    a.demande("delete_session", id=copie)
    a.tue()
    a.demarre()
    liste = a.demande("list_sessions")
    assert [s["id"] for s in liste] == [ou] and liste[0]["title"] == "Nouveau nom"
    assert not list((a.donnees / "sessions").glob(f"{copie}*"))
    return {"roles": [r for r, _ in dits(recule)]}


def ancien_reglage(a, _):
    """Un config.json d'avant, avec la partie du téléphone, se charge toujours."""
    cfg = a.demande("get_config")
    assert cfg["model"]["active_profile"] == "essai" and cfg["agent"]["max_steps"] == 20
    ou = a.conversation()
    a.envoie(ou, "Bonjour")
    a.fin(ou)
    return {}


SANS_MODEL = {"agent": {"compact_without_model": True}}
CAS = {
    "envoi_et_validation": (envoi_et_validation, r_envoi, None),
    "arret": (arret, r_arret, None),
    "message_pendant": (message_pendant, r_pendant, None),
    "coupure": (coupure, r_coupure, None),
    "compaction": (compaction, lambda n, _: texte("Bien."), SANS_MODEL),
    "tache": (tache, lambda n, _: texte("Point fait."), None),
    "gestion": (gestion, lambda n, _: texte("Oui."), None),
    "ancien_reglage": (ancien_reglage, lambda n, _: texte("Oui."),
                       {"phone": {"enabled": False, "token": "a" * 64}}),
}

UUID = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
JOURS = "lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche|Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday"


def neutre(valeur, racine):
    mots = json.dumps(valeur, ensure_ascii=False, indent=1, sort_keys=True)
    for chemin in (os.path.realpath(racine), str(racine)):
        mots = mots.replace(chemin, "<DOSSIER>")
    mots = UUID.sub("<ID>", mots)
    mots = re.sub(r"\d{4}-\d\d-\d\d([T ]\d\d:\d\d(:\d\d)?)?", "<DATE>", mots)
    mots = re.sub(rf"({JOURS})[^\"\\]{{0,40}}20\d\d", "<DATE>", mots)
    return re.sub(r"\b\d\d:\d\d(:\d\d)?\b|\b1[78]\d{11}\b", "<HEURE>", mots)


def joue(nom, programme, sortie):
    cas, repond, reglages = CAS[nom]
    racine = Path(tempfile.mkdtemp(prefix=f"agion-{nom}-"))
    model, a = Model(repond), None
    debut = time.time()
    try:
        a = Agion(programme, racine, model, reglages)
        faits = cas(a, model)
        # Les tailles en caractères dépendent du nom du dossier temporaire.
        (sortie / f"{nom}.requetes.json").write_text(neutre(model.requetes, racine))
        (sortie / f"{nom}.faits.json").write_text(json.dumps(faits, ensure_ascii=False, indent=1))
        return nom, True, f"{time.time() - debut:.1f} s {json.dumps(faits, ensure_ascii=False)}"
    except Exception as erreur:
        return nom, False, f"{erreur}\n{traceback.format_exc()}"
    finally:
        if a:
            a.tue()
        shutil.rmtree(racine, ignore_errors=True)


def main():
    options = argparse.ArgumentParser()
    options.add_argument("--serveur", required=True)
    options.add_argument("--sortie", required=True)
    options.add_argument("cas", nargs="*")
    choix = options.parse_args()
    sortie = Path(choix.sortie)
    sortie.mkdir(parents=True, exist_ok=True)
    noms = choix.cas or list(CAS)
    with ThreadPoolExecutor(4) as ensemble:
        finis = list(ensemble.map(lambda nom: joue(nom, os.path.abspath(choix.serveur), sortie), noms))
    for nom, bon, mots in finis:
        print("ok    " if bon else "ÉCHEC ", nom, mots)
    sys.exit(not all(bon for _, bon, _ in finis))


if __name__ == "__main__":
    main()
