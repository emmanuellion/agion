"""Dit si l'écart entre deux versions d'Agion est réel, sur les tâches que leurs passages ont en commun.

    comparer.py AVANT[,AVANT2] APRES[,APRES2]      noms de dossiers de runs/

Le hasard est mesuré en redistribuant les essais de chaque tâche entre les deux versions : p est la part
des tirages qui font au moins aussi bien. Terminal-Bench compare des réussites, SWE-Atlas des parts de critères.
"""
import collections
import csv
import os
import pathlib
import random
import shlex
import statistics
import sys

ICI = pathlib.Path(__file__).resolve().parent
RUNS = pathlib.Path(os.environ.get("BENCH", pathlib.Path.home() / "agion-bench")) / "runs"
PAS_AGION = {"environnement", "service du modèle", "budget atteint", "vérification impossible"}  # Comme report.py.
TIRAGES = 20000
moyenne = statistics.mean


def lignes(chemin):
    with chemin.open(encoding="utf-8", newline="") as fichier:
        return list(csv.DictReader(fichier))


def lire(nom):
    """Un passage : {tâche: [note de chaque essai]}, ses lignes d'essais.csv, ses réglages."""
    dossier = RUNS / nom
    if not (dossier / "essais.csv").is_file():
        sys.exit(f"{nom} n'a pas de rapport : lance d'abord banc.sh resultat {nom}")
    essais, notes = [ligne for ligne in lignes(dossier / "essais.csv") if ligne["cause"] not in PAS_AGION], collections.defaultdict(list)
    swe = all(ligne["task"].startswith("qa-") for ligne in essais)
    if swe:
        if not (dossier / "notes.csv").is_file():
            sys.exit(f"{nom} n'est pas noté : lance d'abord banc.sh noter {nom}")
        criteres = collections.defaultdict(list)
        for ligne in lignes(dossier / "notes.csv"):
            criteres[ligne["tâche"], ligne.get("essai")].append(ligne["rempli"])
        for (tache, _), remplis in criteres.items():
            if "" not in remplis:
                notes[tache].append(moyenne(map(int, remplis)))
    else:
        for ligne in essais:
            notes[ligne["task"]].append(float(ligne["reward"] or 0) == 1)
    reglages = dossier / "banc.env"
    env = dict(mot.split("=", 1) for mot in shlex.split(reglages.read_text())) if reglages.is_file() else {}
    etat = (dossier / "etat").read_text() if (dossier / "etat").is_file() else ""
    return swe, notes, essais, env, "FINI" in etat


def ensemble(noms):
    lus = [lire(nom) for nom in noms.split(",")]
    notes = collections.defaultdict(list)
    for lu in lus:
        for tache, valeurs in lu[1].items():
            notes[tache] += valeurs
    return lus, notes


def ecart(avant, apres, taches):
    return moyenne(moyenne(apres[tache]) - moyenne(avant[tache]) for tache in taches)


def hasard(avant, apres, taches):
    """(part des tirages au moins aussi hauts, part au moins aussi bas)."""
    vrai, hauts, bas, tirage = ecart(avant, apres, taches), 0, 0, random.Random(1)
    groupes = [(avant[tache] + apres[tache], len(avant[tache])) for tache in taches]
    for _ in range(TIRAGES):
        total = 0
        for valeurs, coupe in groupes:
            melange = tirage.sample(valeurs, len(valeurs))
            total += sum(melange[coupe:]) / (len(valeurs) - coupe) - sum(melange[:coupe]) / coupe
        total /= len(groupes)
        hauts += total >= vrai - 1e-9
        bas += total <= vrai + 1e-9
    return hauts / TIRAGES, bas / TIRAGES


def main():
    lus_avant, avant = ensemble(sys.argv[1])
    lus_apres, apres = ensemble(sys.argv[2])
    lus = lus_avant + lus_apres
    if len({lu[0] for lu in lus}) > 1:
        sys.exit("Un Terminal-Bench et un SWE-Atlas ne se comparent pas.")
    swe = lus[0][0]
    communes = sorted(set(avant) & set(apres))
    if not communes:
        sys.exit("Aucune tâche en commun.")
    marques = dict(reversed(ligne.split()) for ligne in (ICI / ("petit-swe.txt" if swe else "petit-tb.txt")).read_text().splitlines() if ligne[:1] in "+=" and ligne.strip())
    petit = any(lu[3].get("TAILLE") == "petit" for lu in lus) or set(communes) <= set(marques)
    if petit:
        communes = [tache for tache in communes if tache in marques]
    suivies = [tache for tache in communes if not petit or marques[tache] == "+"]
    acquises = [tache for tache in communes if petit and marques[tache] == "="]
    if not suivies:
        sys.exit("Aucune tâche à faire progresser en commun.")

    print(f"# {sys.argv[1]} → {sys.argv[2]}\n")
    alertes = []
    if not all(lu[4] for lu in lus):
        alertes.append("un passage n'est pas fini : les tâches longues manquent, l'écart est faussé")
    if petit and any(lu[3].get("TAILLE") != "petit" for lu in lus):
        alertes.append("un des passages n'est pas un petit banc. Les tâches du petit banc ont été choisies parce qu'elles échouaient dans le complet : "
                       "comparé à lui, tout nouveau passage paraît meilleur. Mesure l'ancienne version sur le petit banc")
    if len({lu[3].get("PARALLEL") for lu in lus}) > 1:
        alertes.append("les passages n'ont pas tourné avec le même nombre d'essais à la fois")
    for cote, groupe in (("avant", lus_avant), ("après", lus_apres)):
        if len({lu[3].get("EMPREINTE") for lu in groupe}) > 1:
            alertes.append(f"les passages « {cote} » n'ont pas la même version d'Agion")
    manquantes = sorted((set(avant) | set(apres)) & (set(marques) if petit else set(avant) | set(apres)) - set(communes))
    if manquantes:
        alertes.append(f"tâches présentes d'un seul côté, laissées de côté : {', '.join(manquantes)}")
    for alerte in alertes:
        print(f"ATTENTION : {alerte}.")

    def montre(notes, taches):
        valeurs = [note for tache in taches for note in notes[tache]]
        part = f"{100 * moyenne(moyenne(notes[tache]) for tache in taches):.1f} %"
        return part if swe else f"{sum(valeurs)}/{len(valeurs)} ({part})"

    vrai = ecart(avant, apres, suivies)
    haut, bas = hasard(avant, apres, suivies)
    quoi = "critères remplis" if swe else "réussites"
    print(f"\n{'Tâches à faire progresser' if petit else 'Toutes les tâches'} ({len(suivies)}), {quoi} : {montre(avant, suivies)} → {montre(apres, suivies)}, {100 * vrai:+.1f} points.")
    if swe:
        entiers = [(sum(note == 1 for tache in communes for note in notes[tache]), sum(len(notes[tache]) for tache in communes)) for notes in (avant, apres)]
        print(f"Réponses sans aucun critère manqué : {entiers[0][0]}/{entiers[0][1]} → {entiers[1][0]}/{entiers[1][1]}.")
    recul = False
    if acquises:
        pertes = [sum(1 - note for tache in acquises for note in notes[tache]) * (3 if not swe else 2) * len(acquises) / sum(len(notes[tache]) for tache in acquises) for notes in (avant, apres)]
        # Ramené à un passage : 2 échecs de plus, ou l'équivalent de 7 points de critères.
        recul = pertes[1] - pertes[0] >= (0.07 * 2 * len(acquises) if swe else 2)
        print(f"Tâches acquises ({len(acquises)}) : {montre(avant, acquises)} → {montre(apres, acquises)}.")

    print("\n## Verdict\n")
    if haut <= 0.05:
        print(f"PROGRÈS crédible (p = {haut:.3f} : le hasard ferait aussi bien {100 * haut:.0f} fois sur 100).")
    elif bas <= 0.05:
        print(f"RECUL crédible (p = {bas:.3f}). Ne garde pas cette correction sans comprendre.")
    elif min(haut, bas) <= 0.25:
        print(f"{'Mieux' if vrai > 0 else 'Moins bien'}, mais PAS DÉMONTRÉ (p = {min(haut, bas):.2f}). Refais un passage de chaque version, puis compare-les ensemble : banc.sh comparer AVANT,AVANT2 APRES,APRES2.")
    else:
        print(f"AUCUN EFFET démontré (p = {min(haut, bas):.2f}). L'écart se confond avec le hasard.")
    if recul:
        print("RÉGRESSION possible sur les tâches acquises : lis leurs échecs avant de garder la correction.")

    print("\n## Par tâche\n\n| Tâche | Avant | Après | Écart |\n|---|---|---|---|")
    for tache in sorted(communes, key=lambda tache: moyenne(apres[tache]) - moyenne(avant[tache])):
        delta = moyenne(apres[tache]) - moyenne(avant[tache])
        if petit or abs(delta) > 1e-9:
            cases = [" ".join(f"{100 * note:.0f} %" for note in notes[tache]) if swe else f"{sum(notes[tache])}/{len(notes[tache])}" for notes in (avant, apres)]
            print(f"| {tache}{' (acquise)' if tache in acquises else ''} | {cases[0]} | {cases[1]} | {100 * delta:+.0f} |")

    groupes = [[ligne for lu in cote for ligne in lu[2] if ligne["task"] in communes] for cote in (lus_avant, lus_apres)]
    causes = [collections.Counter(ligne["cause"] for ligne in groupe if ligne["cause"] and ligne["cause"] != "à noter") for groupe in groupes]
    print("\n## Causes d'échec et coût\n\n| | Avant | Après |\n|---|---|---|")
    for cause in sorted(set(causes[0]) | set(causes[1]), key=lambda cause: -causes[0][cause] - causes[1][cause]):
        print(f"| {cause} | {causes[0][cause]} | {causes[1][cause]} |")
    for titre, cle, unite in (("Durée médiane d'un essai", "agent_s", "s"), ("Étapes, médiane", "steps", "")):
        valeurs = [[float(ligne[cle]) for ligne in groupe if ligne[cle]] for groupe in groupes]
        print(f"| {titre} | " + " | ".join(f"{statistics.median(v):.0f} {unite}".strip() if v else "-" for v in valeurs) + " |")
    print("| Coût moyen d'un essai | " + " | ".join(f"{moyenne(float(ligne['cost']) for ligne in groupe):.3f} $" if groupe else "-" for groupe in groupes) + " |")


if __name__ == "__main__":
    main()
