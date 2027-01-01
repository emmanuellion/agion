#!/usr/bin/env python3
"""Deux Agion, un serveur sshd local et un faux model : la synchronisation de bout en bout.

Chaque cas a son sshd (utilisateur courant, `internal-sftp` forcé), ses deux
`agion-server` et ses dossiers ; ils tournent en même temps. Rien ne sort de
l'ordinateur. Sans droits root, `ChrootDirectory` ne peut pas être essayé ici.

    python3 evals/parcours/deux_ordinateurs.py --serveur chemin/agion-server
"""
import argparse, getpass, hashlib, json, os, secrets, shutil, signal, socket, subprocess, sys, tempfile, time, traceback
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from parcours import Agion, Model, Refus, appel, attend, port_libre, texte


class Sshd:
    def __init__(self, racine):
        self.racine, self.port, self.processus = Path(racine), port_libre(), None
        self.dossier = self.racine / "vps"
        self.dossier.mkdir()
        self.cles = self.racine / "cles"
        self.cles.touch(mode=0o600)
        subprocess.run(["ssh-keygen", "-qt", "ed25519", "-N", "", "-f", self.racine / "hote"], check=True)
        (self.racine / "sshd_config").write_text(f"""Port {self.port}
ListenAddress 127.0.0.1
HostKey {self.racine}/hote
PidFile none
StrictModes no
UsePAM no
AuthorizedKeysFile {self.cles}
AuthenticationMethods publickey
PasswordAuthentication no
KbdInteractiveAuthentication no
Subsystem sftp internal-sftp
ForceCommand internal-sftp -u 0077
DisableForwarding yes
PermitTTY no
PermitUserRC no
""")
        self.demarre()

    def demarre(self):
        self.processus = subprocess.Popen(
            ["/usr/sbin/sshd", "-D", "-e", "-f", self.racine / "sshd_config"],
            stderr=open(self.racine / "sshd.txt", "a"), start_new_session=True)

        def repond():
            with socket.socket() as s:
                return s.connect_ex(("127.0.0.1", self.port)) == 0
        attend(repond, "sshd ne démarre pas")

    def coupe(self):
        """Le serveur et toutes ses connexions, d'un coup."""
        lignes = subprocess.run(["ps", "-axo", "pid=,ppid="], capture_output=True, text=True).stdout.split()
        enfants = {}
        for pid, parent in zip(lignes[::2], lignes[1::2]):
            enfants.setdefault(int(parent), []).append(int(pid))
        famille = [self.processus.pid]
        for pid in famille:
            famille += enfants.get(pid, [])
        for pid in famille:
            try:
                os.kill(pid, signal.SIGKILL)
            except (ProcessLookupError, PermissionError):
                pass  # Déjà fini.
        self.processus.wait()

    def reglages(self, nom):
        return {"enabled": True, "host": "127.0.0.1", "port": self.port, "user": getpass.getuser(),
                "folder": str(self.dossier), "device": nom}


class Monde:
    def __init__(self, programme, racine, repond=None):
        self.racine, self.programme = Path(racine), programme
        self.model = Model(repond or (lambda n, _: texte(f"réponse {n}")))
        self.sshd = Sshd(racine)
        self.a, self.b = self.ordinateur("a"), self.ordinateur("b")

    def ordinateur(self, nom):
        racine = self.racine / nom
        racine.mkdir()
        o = Agion(self.programme, racine, self.model, {"sync": self.sshd.reglages(nom)})
        with open(self.sshd.cles, "a") as f:
            f.write(o.demande("sync_key").strip() + "\n")
        return o

    def ferme(self):
        for o in (self.a, self.b):
            o.tue()
        self.sshd.coupe()


def passe(*ordinateurs):
    for o in ordinateurs:
        etat = o.demande("sync_now")
        assert etat["phase"] == "idle" and not etat["waiting"], etat


def ecrit(o, ou, mots):
    o.envoie(ou, mots)
    return o.fin(ou)


def empreinte(session):
    return hashlib.sha256(json.dumps(session["messages"], sort_keys=True).encode()).hexdigest()


def mots(session, role="user"):
    return [m.get("content") for m in session["messages"] if m["role"] == role]


def ids(o):
    return {s["id"] for s in o.demande("list_sessions")}


def allers_retours(m):
    ou = m.a.conversation()
    attendus = []
    for tour in range(10):
        for o, autre in ((m.a, m.b), (m.b, m.a)):
            attendus.append(f"tour {tour} {o.racine.name}")
            ecrit(o, ou, attendus[-1])
            passe(o, autre)
            la, ici = o.lit(ou), autre.lit(ou)
            assert empreinte(la) == empreinte(ici), (tour, la["messages"][-1], ici["messages"][-1])
            assert mots(ici) == attendus, mots(ici)
    assert len(mots(m.a.lit(ou), "assistant")) == 20 and ids(m.a) == ids(m.b) == {ou}
    return f"20 messages, SHA-256 {empreinte(m.a.lit(ou))[:16]}… des deux côtés"


def arret_brutal(m):
    ou = m.a.conversation()
    for tour in range(5):
        ecrit(m.a, ou, f"avant {tour}")
        m.a.envoie(ou, f"coupé {tour}")
        time.sleep(0.05 * tour)
        m.a.tue()
        m.a.demarre()
        attend(lambda: ou not in m.a.demande("running_sessions"), "reste en cours")
        passe(m.a, m.b)
        assert empreinte(m.a.lit(ou)) == empreinte(m.b.lit(ou))
    attendus = [x for t in range(5) for x in (f"avant {t}", f"coupé {t}")]
    assert mots(m.b.lit(ou)) == attendus, mots(m.b.lit(ou))
    return "5 kill -9 pendant une réponse, 10 messages gardés une seule fois"


def envoi_tue(m):
    """kill -9 pendant que la conversation part vers le serveur."""
    ou = m.a.conversation()
    for tour in range(8):
        ecrit(m.a, ou, f"{tour} " + secrets.token_hex(45_000))
        with ThreadPoolExecutor(1) as fil:
            suite = fil.submit(lambda: m.a.demande("sync_now"))
            time.sleep(0.01 + 0.02 * tour)
            m.a.tue()
            suite.exception()
        m.a.demarre()
    passe(m.a, m.b)
    assert empreinte(m.a.lit(ou)) == empreinte(m.b.lit(ou)) and len(mots(m.b.lit(ou))) == 8
    assert ids(m.b) == {ou}
    return "8 kill -9 pendant l'envoi, rien de perdu ni de doublé"


def coupure(m):
    ou = m.a.conversation()
    ecrit(m.a, ou, "en ligne")
    passe(m.a, m.b)
    m.sshd.coupe()
    debut = time.time()
    ecrit(m.a, ou, "hors ligne 1")
    ecrit(m.a, ou, "hors ligne 2")
    duree = time.time() - debut
    etat = m.a.demande("sync_now")
    assert etat["phase"] == "offline", etat
    m.sshd.demarre()
    passe(m.a, m.b)
    for tour in range(5):  # Coupures au milieu d'un envoi.
        ecrit(m.a, ou, f"{tour} " + secrets.token_hex(45_000))
        with ThreadPoolExecutor(1) as fil:
            suite = fil.submit(lambda: m.a.demande("sync_now"))
            time.sleep(0.02 * tour)
            m.sshd.coupe()
            suite.result()
        m.sshd.demarre()
    passe(m.a, m.b)
    assert empreinte(m.a.lit(ou)) == empreinte(m.b.lit(ou)) and len(mots(m.b.lit(ou))) == 8
    return f"6 coupures, 8 messages gardés ; 2 réponses hors ligne en {duree:.1f} s"


def deux_a_la_fois(m):
    """Hors ligne des deux côtés, puis ensemble : les deux versions restent."""
    ou = m.a.conversation()
    ecrit(m.a, ou, "commun")
    passe(m.a, m.b)
    m.sshd.coupe()
    ecrit(m.a, ou, "écrit sur a")
    ecrit(m.b, ou, "écrit sur b")
    m.sshd.demarre()
    with ThreadPoolExecutor(2) as fils:
        list(fils.map(lambda o: o.demande("sync_now"), (m.a, m.b)))
    for _ in range(3):  # La copie part au passage qui suit celui qui l'a faite.
        passe(m.a, m.b)
    assert ids(m.a) == ids(m.b) and len(ids(m.a)) == 2, (ids(m.a), ids(m.b))
    for une in ids(m.a):
        assert empreinte(m.a.lit(une)) == empreinte(m.b.lit(une))
    versions = sorted(mots(m.a.lit(une)) for une in ids(m.a))
    assert versions == [["commun", "écrit sur a"], ["commun", "écrit sur b"]], versions
    return "2 versions gardées, identiques des deux côtés"


def un_seul_ecrit(m):
    """En ligne, l'autre ordinateur est prévenu tant qu'une réponse est en cours."""
    ou = m.a.conversation()
    ecrit(m.a, ou, "commun")
    passe(m.a, m.b)
    m.model.repond = lambda *_: ([3, {"content": "lente"}], "stop")
    m.a.envoie(ou, "occupé")
    time.sleep(1)
    refus = None
    try:
        m.b.envoie(ou, "en même temps")
    except Exception as erreur:
        refus = str(erreur)
    m.a.fin(ou)
    m.model.repond = lambda *_: texte("vite")
    assert refus, "b a pu écrire pendant la réponse de a"
    passe(m.a)
    try:  # Ce que a vient d'écrire arrive d'abord, pour être lu avant de répondre.
        m.b.envoie(ou, "après")
        raise AssertionError("b a répondu sans avoir vu les messages de a")
    except Refus as erreur:
        assert "a continué sur a" in str(erreur), erreur
    attend(lambda: ou not in m.b.demande("running_sessions"), "reste en cours")
    ecrit(m.b, ou, "après")
    passe(m.b, m.a)
    assert mots(m.a.lit(ou)) == ["commun", "occupé", "après"], mots(m.a.lit(ou))
    return "refus : " + refus


def inconnus(m):
    """Le dossier du projet et la connexion au model n'existent pas sur l'autre ordinateur."""
    o = m.a
    o.tue()
    cfg = json.loads((o.donnees / "config.json").read_text())
    essai = cfg["model"]["profiles"][0]
    ailleurs = essai["base_url"].replace("127.0.0.1", "localhost")
    cfg["model"]["profiles"].append({**essai, "id": "ailleurs", "name": "Ailleurs", "base_url": ailleurs})
    (o.donnees / "config.json").write_text(json.dumps(cfg))
    o.demarre()
    choix = {"profile": "essai", "model": "essai", "context_window": 128000, "text_only": False,
             "messages_api": False, "effort": "medium"}
    sans_dossier, sans_connexion = o.conversation(), o.conversation()
    projet = m.racine / "projet-de-a"
    projet.mkdir()
    o.demande("set_session_workspace", id=sans_dossier, workspace=str(projet))
    o.demande("set_session_model", id=sans_connexion, choice={**choix, "profile": "ailleurs"})
    for ou in (sans_dossier, sans_connexion):
        ecrit(o, ou, "sur a")
    passe(o)
    shutil.rmtree(projet)
    passe(m.b)
    dits = {}
    for nom, ou in (("dossier", sans_dossier), ("connexion", sans_connexion)):
        try:
            ecrit(m.b, ou, "sur b")
            dits[nom] = "envoyé"
        except Refus as erreur:
            dits[nom] = str(erreur)
        assert mots(m.b.lit(ou))[0] == "sur a", nom
    assert not projet.exists(), "le dossier absent a été recréé"
    assert "n'existe plus" in dits["connexion"] and "sur cet ordinateur" in dits["dossier"], dits
    m.b.demande("set_session_model", id=sans_connexion, choice=choix)
    ecrit(m.b, sans_connexion, "sur b")
    passe(m.b, o)
    assert o.lit(sans_dossier)["workspace"] == str(projet)
    assert mots(o.lit(sans_connexion)) == ["sur a", "sur b"]
    return "refus clairs, puis la conversation continue avec une autre connexion"


def corbeille(m):
    ou = m.a.conversation()
    ecrit(m.a, ou, "à garder")
    passe(m.a, m.b)
    avant = empreinte(m.a.lit(ou))
    m.b.demande("delete_session", id=ou)
    passe(m.b, m.a)
    assert not ids(m.a) and not ids(m.b), (ids(m.a), ids(m.b))
    gardee, = m.a.demande("sync_room")["trash"]
    m.a.demande("sync_restore", id=gardee["id"])
    passe(m.a, m.b)
    assert empreinte(m.a.lit(ou)) == empreinte(m.b.lit(ou)) == avant
    return "supprimée des deux côtés, puis reprise à l'identique"


def cle_seule(m):
    """Ce que la clé de synchronisation ouvre, et ce qu'elle n'ouvre pas."""
    cle = m.racine / "essai"
    subprocess.run(["ssh-keygen", "-qt", "ed25519", "-N", "", "-f", cle], check=True)
    with open(m.sshd.cles, "a") as f:
        f.write(cle.with_suffix(".pub").read_text())
    base = ["ssh", "-F", "/dev/null", "-i", str(cle), "-o", "IdentitiesOnly=yes", "-o", "IdentityAgent=none",
            "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=no", "-o", "UserKnownHostsFile=/dev/null",
            "-o", "LogLevel=ERROR", "-p", str(m.sshd.port)]

    def ssh(*options, suite=()):
        try:
            return subprocess.run([*base, *options, "127.0.0.1", *suite], stdin=subprocess.DEVNULL,
                                  capture_output=True, text=True, timeout=4)
        except subprocess.TimeoutExpired as fini:
            return subprocess.CompletedProcess(fini.cmd, 99, (fini.stdout or b"").decode(), (fini.stderr or b"").decode())
    marque = m.racine / "marque"
    for nom, essai in {"commande": ssh(suite=[f"touch {marque}; echo ouvert"]),
                       "terminal": ssh("-tt", suite=[f"touch {marque}; echo ouvert"])}.items():
        assert "ouvert" not in essai.stdout and not marque.exists(), (nom, essai)
    retour = ssh("-N", "-o", "ExitOnForwardFailure=yes", "-R", f"{port_libre()}:127.0.0.1:{m.sshd.port}")
    assert retour.returncode == 255 and "forward" in retour.stderr, retour
    port = port_libre()
    tunnel = subprocess.Popen([*base, "-N", "-L", f"{port}:127.0.0.1:{m.sshd.port}", "127.0.0.1"],
                              stderr=subprocess.DEVNULL)
    try:
        def relie():
            try:
                return socket.create_connection(("127.0.0.1", port), 1)
            except OSError:
                return None
        with attend(relie, "le client ssh n'écoute pas") as s:
            s.settimeout(3)
            try:
                recu = s.recv(20)
            except ConnectionResetError:
                recu = b""
            assert recu == b"", recu
    finally:
        tunnel.kill()
    return "ni commande, ni terminal, ni redirection locale ou distante"


def pont(m):
    """`ssh` depuis l'agent d'Agion et depuis (un faux) Claude Code : fermé, ouvert, expiré."""
    o, phrase, banc = m.a, "phrase d'essai", m.racine / "banc"
    banc.mkdir()
    cle = banc / "cle"
    subprocess.run(["ssh-keygen", "-qt", "ed25519", "-N", phrase, "-f", cle], check=True)
    port = port_libre()
    reglage = (m.racine / "sshd_config").read_text().replace(f"Port {m.sshd.port}", f"Port {port}")
    reglage = reglage.replace(str(m.sshd.cles), f"{cle}.pub").replace("ForceCommand internal-sftp -u 0077\n", "")
    (banc / "sshd_config").write_text(reglage)
    serveur = subprocess.Popen(["/usr/sbin/sshd", "-D", "-f", banc / "sshd_config"], stderr=subprocess.DEVNULL)
    ssh = (f"ssh -F /dev/null -i {cle} -o BatchMode=yes -o StrictHostKeyChecking=no -o LogLevel=ERROR "
           f"-o UserKnownHostsFile=/dev/null -o ConnectTimeout=5 -p {port} 127.0.0.1 true")
    # Le faux Claude Code essaie, note le résultat et s'arrête.
    faux = o.racine / "maison/.local/bin/claude"
    faux.parent.mkdir(parents=True)
    faux.write_text(f"#!/bin/sh\n{ssh} </dev/null\necho $? >> {banc}/claude\n")
    faux.chmod(0o755)
    o.tue()
    cfg = json.loads((o.donnees / "config.json").read_text())
    cfg["agent"] = {**cfg["agent"], "approval_mode": "auto_all", "sandbox_enabled": False, "shell_enabled": True}
    cfg["passage"] = {"host": "essai", "key": str(cle)}
    essai = cfg["model"]["profiles"][0]
    cfg["model"]["profiles"].append({**essai, "id": "claude", "name": "Claude", "base_url": "claude-code:", "api_key": ""})
    (o.donnees / "config.json").write_text(json.dumps(cfg))
    o.demarre()
    choix = {"profile": "essai", "model": "essai", "context_window": 128000, "text_only": False,
             "messages_api": False, "effort": "medium"}
    notes = banc / "agion"
    m.model.repond = lambda _, r: (texte("fini") if r["messages"][-1]["role"] == "tool"
                                   else appel("run_command", command=f"{ssh}; echo $? >> {notes}"))
    une, autre = o.conversation(), o.conversation()

    def par_agion(ou):
        ecrit(o, ou, "essaie")
        return notes.read_text().split()[-1] == "0"

    def par_claude(ou):
        avant = (banc / "claude").read_text() if (banc / "claude").exists() else ""
        o.demande("set_session_model", id=ou, choice={**choix, "profile": "claude"})
        ecrit(o, ou, "essaie")
        o.demande("set_session_model", id=ou, choice=choix)
        apres = (banc / "claude").read_text()
        assert apres != avant, "le faux Claude Code n'a pas tourné"
        return apres.split()[-1] == "0"

    try:
        vus = {"fermé": (par_agion(une), par_claude(une))}
        try:
            o.demande("open_passage", sessionId=une, minutes=1, passphrase="fausse")
            raise AssertionError("ouvert avec une fausse phrase")
        except Refus:
            pass
        etat = o.demande("open_passage", sessionId=une, minutes=1, passphrase=phrase)
        vus["ouvert"] = (par_agion(une), par_claude(une))
        vus["autre conversation"] = (par_agion(autre), par_claude(autre))
        time.sleep(max(0, etat["open"]["until"] / 1000 - time.time()) + 0.5)
        vus["expiré"] = (par_agion(une), par_claude(une))
        o.demande("open_passage", sessionId=une, minutes=5, passphrase=phrase)
        o.demande("close_passage")
        vus["refermé"] = (par_agion(une), par_claude(une))
        attendu = {nom: (nom == "ouvert",) * 2 for nom in vus}
        assert vus == attendu, vus
        return "ssh passe pont ouvert seulement, par Agion et Claude Code : " + ", ".join(vus)
    finally:
        serveur.kill()


CAS = [allers_retours, arret_brutal, envoi_tue, coupure, deux_a_la_fois, un_seul_ecrit, inconnus, corbeille, cle_seule, pont]


def joue(cas, programme, garde):
    racine = tempfile.mkdtemp(prefix=f"agion-deux-{cas.__name__}-", dir="/tmp")
    monde, debut = None, time.time()
    try:
        monde = Monde(programme, racine)
        dit = cas(monde)
        return True, f"réussi  {cas.__name__:16} {time.time() - debut:5.1f} s  {dit}"
    except Exception:
        return False, f"ÉCHEC   {cas.__name__:16} {racine}\n{traceback.format_exc()[-1800:]}"
    finally:
        if monde:
            monde.ferme()
        if not garde:
            shutil.rmtree(racine, ignore_errors=True)


def main():
    lit = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    lit.add_argument("--serveur", required=True)
    lit.add_argument("--garde", action="store_true", help="garder les dossiers")
    lit.add_argument("cas", nargs="*")
    choix = lit.parse_args()
    programme = str(Path(choix.serveur).resolve())
    choisis = [c for c in CAS if not choix.cas or c.__name__ in choix.cas]
    with ThreadPoolExecutor(len(choisis)) as fils:
        resultats = list(fils.map(lambda c: joue(c, programme, choix.garde), choisis))
    print("\n".join(dit for _, dit in resultats))
    sys.exit(0 if all(bien for bien, _ in resultats) else 1)


if __name__ == "__main__":
    main()
