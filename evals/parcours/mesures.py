#!/usr/bin/env python3
"""Temps et mémoire d'Agion sur une copie de conversations réelles.

    python3 evals/parcours/mesures.py --sessions dossier-copié --sortie mesures.json \\
        avant=chemin/agion-server apres=chemin/agion-server

Les versions passent à tour de rôle, pour que l'état de l'ordinateur pèse autant
sur chacune. Les copies perdent leur dossier de projet et leur compte : rien de
ce qui est mesuré ne touche à un projet ni à un service. Aucun contenu n'est affiché.
"""
import argparse, json, shutil, statistics, subprocess, tempfile, time
from pathlib import Path

from parcours import Agion, Model, appel, texte


def prepare(source, racine):
    """Les conversations, rattachées au faux service, et l'id de la plus grosse."""
    cible = racine / "donnees" / "sessions"
    cible.mkdir(parents=True)
    tailles = {}
    for fichier in source.glob("*.json"):
        session = json.loads(fichier.read_text())
        session.update(claude=None, workspace=None, worktree=None, keep_warm=False, chat=False, collection=None,
                       choice={"profile": "essai", "model": "essai", "effort": "medium", "context_window": 128000})
        copie = cible / fichier.name
        copie.write_text(json.dumps(session, ensure_ascii=False, indent=2))
        tailles[session["id"]] = copie.stat().st_size
    return max(tailles, key=tailles.get)


def chrono(travail):
    debut = time.perf_counter()
    travail()
    return (time.perf_counter() - debut) * 1000


def memoire(pid):
    return int(subprocess.check_output(["ps", "-o", "rss=", "-p", str(pid)])) / 1024


def etapes(n, _):
    return texte("Fini.") if n % 6 == 5 else appel("list_dir", path=".")


def un_passage(programme, modele, grosse):
    racine = Path(tempfile.mkdtemp(prefix="agion-mesure-"))
    try:
        shutil.copytree(modele / "donnees", racine / "donnees")
        model = Model(etapes)
        a = Agion(programme, racine, model)
        try:
            a.tue()
            faits = {"démarrage (ms)": a.demarre() * 1000}
            time.sleep(0.5)
            faits["mémoire au repos (Mo)"] = memoire(a.processus.pid)
            faits["liste des sessions (ms)"] = chrono(lambda: a.brut("list_sessions"))
            faits["ouverture de la plus grosse (ms)"] = chrono(lambda: a.brut("get_session", id=grosse))
            faits["enregistrement complet (ms)"] = chrono(lambda: a.brut("rename_session", id=grosse, title="Essai"))
            vu = a.ecoute()
            a.envoie(grosse, "Regarde")
            a.fin(grosse)
            del vu
            # Entre deux étapes : enregistrer, préparer la requête, l'envoyer.
            faits["réponse de 6 étapes sur la plus grosse (ms)"] = (model.fin - model.debut) * 1000
            faits["mémoire après (Mo)"] = memoire(a.processus.pid)
        finally:
            a.tue()
        return faits
    finally:
        shutil.rmtree(racine, ignore_errors=True)


def chronometre(model_class):
    """Note l'heure de la première et de la dernière requête."""
    ancien = model_class.__init__

    def nouveau(self, repond):
        def note(n, corps):
            self.fin = time.perf_counter()
            if n == 0:
                self.debut = self.fin
            return repond(n, corps)
        ancien(self, note)
    model_class.__init__ = nouveau


def main():
    options = argparse.ArgumentParser()
    options.add_argument("--sessions", required=True, type=Path)
    options.add_argument("--sortie", required=True, type=Path)
    options.add_argument("--essais", type=int, default=10)
    options.add_argument("versions", nargs="+")
    choix = options.parse_args()
    versions = dict(v.split("=", 1) for v in choix.versions)
    chronometre(Model)
    modele = Path(tempfile.mkdtemp(prefix="agion-modele-"))
    try:
        grosse = prepare(choix.sessions, modele)
        essais = {nom: [] for nom in versions}
        for _ in range(choix.essais):
            for nom, programme in versions.items():
                essais[nom].append(un_passage(programme, modele, grosse))
    finally:
        shutil.rmtree(modele, ignore_errors=True)
    choix.sortie.write_text(json.dumps(essais, ensure_ascii=False, indent=1))
    for mesure in next(iter(essais.values()))[0]:
        ligne = f"{mesure:46}"
        for nom in versions:
            valeurs = [e[mesure] for e in essais[nom]]
            ligne += f" | {nom} {statistics.median(valeurs):8.1f} ± {statistics.stdev(valeurs) if len(valeurs) > 1 else 0:5.1f}"
        print(ligne)


if __name__ == "__main__":
    main()
