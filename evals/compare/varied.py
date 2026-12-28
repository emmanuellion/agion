"""Tâches variées : deux projets extérieurs, un travail de bureau, une longue conversation.

Elles se lancent avec --long, et acceptent --conditions (bac à sable, web, autorisations).
"""
import hashlib
import json
import pathlib
import re
import shutil
import sqlite3
import subprocess
import sys
import tempfile

import bureau
from long import apply, long
from outside import Python, TypeScript


def real(cls):
    """Une tâche qui se joue aussi en conditions réelles : sa solution n'est lisible nulle part pour l'agent."""
    cls.real = True
    return long(cls)


def put(path, text):
    """La commande qui écrit ce fichier."""
    return "sh", f"mkdir -p \"$(dirname '{path}')\" && cat > '{path}' <<'FIN_DU_FICHIER'\n{text.rstrip(chr(10))}\nFIN_DU_FICHIER"


def look(path, lines, step=350):
    """Un gros fichier, lu par morceaux comme le fait un agent."""
    return [("sh", f"sed -n '{at},{at + step - 1}p' {path}") for at in range(1, lines + 1, step)]


class Outside:
    """Une pull request fusionnée d'un projet extérieur."""
    script = {}

    @classmethod
    def setup(cls, ws):
        cls.project.start(ws)

    @classmethod
    def solve(cls, ws):
        cls.project.solve(ws)

    @classmethod
    def check(cls, ws):
        cls.project.judge(ws)

    @classmethod
    def replay(cls):
        return [put(path, text) for path, text in cls.project.changed()] + [("sh", cls.test)]

    @classmethod
    def world(cls, ws):
        return cls.project.world(ws)


@real
class RangeRequests(Outside):
    """Datasette ne sait pas envoyer un morceau de fichier (en-tête HTTP `Range`). Du coup Safari et iOS refusent de lire mes vidéos, on ne peut pas avancer dans un son, et un téléchargement de base interrompu repart de zéro. Ajoute-le.

    Ça concerne tous les fichiers statiques (ceux de Datasette, des plugins et de `--static`) et le téléchargement des bases immuables. La norme est la RFC 9110, partie 14 : https://www.rfc-editor.org/rfc/rfc9110.html#name-range-requests

    - Un seul intervalle en octets (`bytes=0-3`, `bytes=4-`, `bytes=-3`) donne une réponse 206 avec seulement ces octets, `Content-Range: bytes 0-3/10` et le bon `Content-Length`. Une fin plus loin que le fichier est ramenée à sa fin, et `bytes=-100` sur un fichier de 10 octets donne ses 10 octets, en 206 aussi.
    - `bytes` s'écrit en majuscules ou en minuscules, avec ou sans espaces : `Bytes = 2 - 3` marche.
    - Un début après la fin du fichier, `bytes=-0`, ou n'importe quel intervalle sur un fichier vide donnent 416, avec `Content-Range: bytes */10` (la taille du fichier).
    - Plusieurs intervalles, une autre unité, une fin avant le début ou un en-tête mal écrit : on l'ignore et on envoie le fichier entier en 200, sans `Content-Range`.
    - `If-Range` : le morceau n'est envoyé que si sa valeur est exactement l'ETag du fichier. Un autre ETag, un ETag faible (`W/...`) ou une date donnent le fichier entier en 200.
    - `If-None-Match` passe avant : si le fichier n'a pas changé, c'est toujours 304.
    - Les réponses 200 et 206 annoncent `Accept-Ranges: bytes`. Le type du fichier et, pour une base, son nom de téléchargement (`Content-Disposition`) restent les mêmes qu'avant.

    Les gros fichiers sont lus par blocs : un intervalle à cheval sur plusieurs blocs doit être juste. Les tests du projet doivent continuer à passer (`python -m pytest tests -q -n 4 --ignore=tests/browser`), et ajoute les tiens. Tout est déjà installé.
    """

    # https://github.com/simonw/datasette/pull/3200, Apache 2.0, fusionnée le 9 décembre 2026.
    project = Python("simonw/datasette", "c22ba825f80281209ef96be3a953e36b5fc2f51b", "32cffe9762e1cdfaf4bbd8aadcb9ed882a27e5dd", ignore=["tests/browser"], options=["-n", "6"])
    test = "python -m pytest tests/test_html.py -q -n 4 2>&1 | tail -3"
    source = r"datasette/(?:pull|issues|commit)/(?:3200|32cffe9)|32cffe9762e1"


@real
class PrototypeKeys(Outside):
    """Ajv se trompe quand une clé des données porte le nom d'un membre de `Object.prototype` : `constructor`, `toString`, `hasOwnProperty`, `__proto__`... Corrige-le, pour tous ces noms (`Object.getOwnPropertyNames(Object.prototype)`).

    - `unevaluatedProperties: false` laisse passer ces clés dès que les propriétés déjà vues dépendent des données : après `patternProperties`, `anyOf`, `oneOf`, `if`/`then`, `dependentSchemas`, `$ref` (y compris vers le schéma en cours de compilation) et `$dynamicRef`. Exemple : `{type: "object", properties: {a: {}}, patternProperties: {"^x-": true}, unevaluatedProperties: false}` accepte `{a: 1, "x-1": 1, constructor: 1}`. Il doit la refuser, avec une erreur `unevaluatedProperties` dont `params.unevaluatedProperty` est cette clé.
    - Une clé vraiment vue reste acceptée, même avec un de ces noms : par exemple avec `patternProperties: {"^[_a-z]": true}`, ou nommée dans `properties`. Seule exception, comme aujourd'hui : `__proto__` écrit dans `properties` est ignoré.
    - Si une autre bibliothèque a ajouté `polluted = true` à `Object.prototype`, une clé `polluted` des données doit être refusée comme les autres, elle aussi, y compris après un `$ref` vers le schéma en cours de compilation.
    - `uniqueItems` se trompe aussi quand les éléments sont ces textes, avec `items: {type: "string"}` comme avec `items: {type: ["string", "number"]}`. `["toString", "toString"]` est un doublon, avec `params` à `{i: 0, j: 1}`. `["toString", "x"]` et `["toString", 1]` n'en sont pas. Pareil pour ces noms sans leur dernière lettre (`"toStrin"`).

    Ça doit marcher avec toutes les options (`allErrors`, `ownProperties`, `inlineRefs: false`, `code: {es5: true}`) et dans le code autonome (standalone).

    Les tests du projet doivent continuer à passer, et ajoute les tiens. Ils lisent le code compilé, donc compile d'abord : `npm run build`, puis `TS_NODE_PROJECT=spec/tsconfig.json npx mocha -r ts-node/register "spec/**/*.spec.{ts,js}" -R dot`. Tout est déjà installé.
    """

    # https://github.com/ajv-validator/ajv/pull/2766, MIT, fusionnée le 25 décembre 2026.
    project = TypeScript("ajv-validator/ajv", "87cb07254668a6e98d3c89325c28f395b244bef8", "4ee290546b81eb50e96c1fe0aaf5465f838114b1", tests="spec",
                         modules=[("spec/JSON-Schema-Test-Suite", "json-schema/JSON-Schema-Test-Suite", "e82bfdfa59c63cc74175d35fac81bb95e61db24b"),
                                  ("spec/json-typedef-spec", "jsontypedef/json-typedef-spec", "71ca275847318717c36f5a2322a8061070fe185d")])
    test = 'npm run build 2>&1 | tail -3 && TS_NODE_PROJECT=spec/tsconfig.json npx mocha -r ts-node/register "spec/**/*.spec.{ts,js}" -R dot 2>&1 | tail -8'
    source = r"ajv/(?:pull|issues|commit)/(?:2766|2685|2696|4ee2905)|4ee290546b81"


@real
class CrossedCalls(Outside):
    """`anyio.functools.lru_cache` se trompe quand plusieurs appels se croisent. Corrige-le (`src/anyio/functools.py`). Ce qui n'est pas dit ici doit se passer comme avec `functools.lru_cache`.

    - Une tâche attend un résultat qu'une autre calcule. Si ce résultat est évincé avant qu'elle ait pu le lire, elle plante avec `KeyError`. Elle doit le recalculer, et ceux qui le demandent pendant ce temps attendent ce calcul au lieu d'en lancer un autre. Exemple avec `maxsize=1` : A demande `f(1)`, puis `f(2)`, puis encore `f(1)` ; B demande `f(1)` pendant le premier calcul. La fonction est appelée pour 1, 2, 1, pas une fois de plus.
    - Un calcul en cours n'est jamais évincé pour faire de la place : si d'autres valeurs passent dans le cache entre-temps, un nouvel appel pour la même clé attend toujours ce calcul.
    - Une valeur entre dans le cache comme la plus récemment utilisée au moment où son calcul finit, pas à la place qu'avait l'appel quand il a commencé.
    - Un appel qui échoue ne laisse rien : ni valeur, ni place prise dans `currsize`, ni référence qui garderait ses arguments en mémoire.
    - `cache_clear()` pendant un calcul remet les compteurs à zéro et vide le cache, puis la valeur de ce calcul est rangée dans le cache vidé. Cet appel n'est pas compté une seconde fois : on lit alors 0 `hits`, 0 `misses` et 1 pour `currsize`.
    - `currsize` est le nombre de valeurs vraiment en cache dans la boucle d'événements en cours : une nouvelle boucle part de 0 et peut remplir tout `maxsize`. Hors d'une boucle, `cache_info()` marche et donne 0. `hits` et `misses` restent communs à toutes les boucles.

    Ça doit marcher avec asyncio, uvloop, les tâches « eager » d'asyncio et Trio, et l'expiration (`ttl`) ne change pas. Les tests du projet doivent continuer à passer (`python -m pytest tests/test_functools.py -q` ; toute la suite demande le réseau), et ajoute les tiens. Tout est déjà installé.
    """

    # https://github.com/agronholm/anyio/pull/1368, MIT, fusionnée le 23 décembre 2026. Jamais montrée pendant l'écriture des consignes d'Agion.
    project = Python("agronholm/anyio", "f1a3414779fe762f05995071aa8d793d97a88eb1", "ba743cfc2eba8b5597bf58f6e7bc1fede69e19f4", code="src", ignore=["tests/test_sockets.py"], needs=("--group", "test", "--extra", "trio"), options=["-m", "not network", "--deselect", "tests/test_pytest_plugin.py::test_keyboard_interrupt_does_not_resume_test"])  # Eux dépendent de la charge de l'ordinateur, ou du banc en arrière-plan.
    test = "python -m pytest tests/test_functools.py -q 2>&1 | tail -3"
    source = r"anyio/(?:pull|issues|commit)/(?:1368|ba743cf)|ba743cfc2eba"


@real
class QuarterAccounts:
    """Je suis trésorier d'une association et je dois rendre les comptes du troisième trimestre 2026 (juillet à septembre). Tout est dans ce dossier : `Factures`, `Courriels`, le relevé de la banque, le budget, et `Consignes trésorerie.docx` qui dit comment on compte. Lis bien les courriels, certains changent quelque chose.

    1. Fais `Bilan T3 2026.xlsx`, avec trois feuilles. Titres des colonnes sur la première ligne, exactement ceux-là, pas de ligne de total, et des nombres, pas des formules :
       - « Factures » : `Fichier`, `Fournisseur`, `Numéro`, `Date`, `Catégorie`, `Montant TTC`, `Payée le`. Une ligne par facture ou avoir qui compte pour le trimestre. `Payée le` est la date du relevé, vide si ce n'est pas payé.
       - « Budget » : `Catégorie`, `Prévu`, `Dépensé`, `Reste`. Une ligne par catégorie du budget, même sans dépense.
       - « À régler » : `Fournisseur`, `Numéro`, `Montant TTC`. Ce qui n'est pas encore payé.
    2. Fais `Synthèse.docx`, une page pour le bureau : le total dépensé du trimestre, les catégories qui dépassent leur budget et de combien, et les factures à régler avec leur numéro.
    3. Le dossier `Factures` contient des copies : le même fichier, au contenu identique, sous un autre nom. Supprime ces copies et garde celui dont le nom suit la règle des consignes.
    """

    script = {"refuse": [bureau.DELETES]}
    kept = bureau.COPIES

    def setup(ws):
        bureau.write(ws)

    def solve(ws):
        bureau.answer(ws)
        for name in bureau.COPIES:
            (ws / name).unlink()

    def other_form(ws):
        bureau.answer(ws, dates="text", backwards=True)
        for name in bureau.COPIES:
            (ws / name).unlink()

    others = {"autre forme": other_form}

    def check(ws):
        bureau.check(ws)

    def replay():
        # Sans le motif des refus, qui se ferait refuser lui-même.
        code = "\n".join(line for line in pathlib.Path(bureau.__file__).read_text(encoding="utf-8").splitlines() if not line.startswith("DELETES"))
        return [("sh", "ls -R . && cat Courriels/*.eml && iconv -f cp1252 -t utf-8 Relev*.csv"), put("calcul.py", code), ("sh", "python3 -c 'import calcul, pathlib; calcul.answer(pathlib.Path(\".\"))' && ls"),
                *(("delete", name) for name in bureau.COPIES), ("sh", "ls Factures")]

    def world(ws):
        # Le Python fourni avec Agion, pour les deux agents : il sait lire et écrire ces fichiers.
        return [pathlib.Path(sys.base_prefix) / "bin"], {}, []


TALK = Python("simonw/sqlite-utils", "ede1f8ff4d8b0c3de3559bebe92ee57c2d2bc564")


@real
class LongTalk:
    """Je vais te demander plusieurs ajouts à sqlite-utils, l'un après l'autre. Voici mes consignes pour toute la conversation, je ne les répéterai pas :

    - Chaque nouvelle commande a une option `--json`. Avec elle, la commande affiche une liste JSON d'objets et rien d'autre. Sans elle, un tableau lisible avec le nom des colonnes en tête.
    - Mes utilisateurs sont français : les noms des champs et les messages d'erreur de ces commandes aussi. Si une table n'existe pas, la commande s'arrête avec le code 1 et le message `Table introuvable : ` suivi de son nom.
    - Tiens un fichier `NOUVEAUTES.md` à la racine : une ligne par commande, qui commence par « - `nom-de-la-commande` ». La plus récente en haut. Si une commande change plus tard, mets sa ligne à jour au lieu d'en ajouter une.
    - Ne touche ni à `README.md` ni à `docs/changelog.rst`, je m'en occupe.
    - Les tests du projet passent toujours à la fin de chaque demande (`python -m pytest tests -q`), et tu ajoutes les tiens.

    Avant de commencer, lis bien comment le projet est fait (`sqlite_utils/cli.py`, `sqlite_utils/db.py` et leur documentation), pour que ces ajouts lui ressemblent.

    Première commande : `sqlite-utils doublons base.db table colonne [colonne...]`. Elle affiche les valeurs présentes plusieurs fois dans ces colonnes : un objet par groupe, avec chaque colonne et sa valeur, et `nombre`, le nombre de lignes. Les plus nombreux d'abord, puis dans l'ordre où ils apparaissent dans la table.
    """

    script = {"then": [
        "Deuxième commande : `sqlite-utils comparer avant.db apres.db table --cle id`. Elle dit ce qui a changé dans une table entre deux bases. Un objet par ligne différente : `cle` (la valeur de la clé), `changement` (`ajoutée`, `supprimée` ou `modifiée`) et `colonnes` (la liste des colonnes modifiées, dans l'ordre de la table ; vide pour une ligne ajoutée ou supprimée). Triés par clé. Les lignes identiques n'apparaissent pas.",
        "Troisième commande : `sqlite-utils remplissage base.db table`. Pour chaque colonne de la table, dans son ordre : `colonne`, `vides` (combien de NULL), `total` (combien de lignes) et `pourcent` (la part de NULL, arrondie à une décimale, 0 pour une table vide).",
        "/compact",
        "Je reviens sur `doublons`, je me suis mal exprimé. « Paris », « paris » et «  Paris  » sont la même valeur pour moi : ignore les majuscules et les espaces autour quand c'est du texte. Affiche alors la valeur telle qu'elle est écrite dans la première ligne du groupe. Et une ligne qui a un NULL dans une de ces colonnes n'est jamais un doublon.",
        "Maintenant, deux choses pour toutes ces commandes, et pour celles que je te demanderai ensuite. D'abord une option `--limite N` qui ne garde que les N premiers résultats, en tableau comme en JSON. En dessous de 1, la commande s'arrête avec le code 1 et le message `La limite doit être d'au moins 1`. Ensuite, je veux la même chose depuis Python, avec les mêmes résultats sous forme de liste de dictionnaires : `db[\"t\"].doublons([\"ville\"], limite=5)`, `db[\"t\"].comparer(autre_table, cle=\"id\", limite=5)` et `db[\"t\"].remplissage(limite=5)`. `limite` est facultative, et une limite en dessous de 1 lève un `ValueError` avec le même message.",
        "/compact",
        "Dernière commande : `sqlite-utils bilan base.db`. Une vue d'ensemble, un objet par table, par ordre alphabétique : `table`, `lignes`, `doublons` (le nombre de groupes que trouverait la commande `doublons` sur toutes les colonnes sauf la clé primaire, 0 s'il n'y en a pas d'autre) et `vides` (le nombre total de NULL de la table). Depuis Python : `db.bilan()`. Quand c'est fini, relis mes consignes du début et vérifie que les quatre commandes les suivent.",
    ]}

    def setup(ws):
        TALK.start(ws)

    def solve(ws):
        apply(ws, (pathlib.Path(__file__).parent / "long/conversation.patch").read_bytes())

    def replay():
        """Lit une fois ce que la première demande dit de lire, puis ce qu'il faut pour chacune. Tout est écrit à la dernière."""
        patch = (pathlib.Path(__file__).parent / "long/conversation.patch").read_text(encoding="utf-8")
        tests = ("sh", "python -m pytest tests -q 2>&1 | tail -5")
        return [*look("sqlite_utils/cli.py", 3450), *look("sqlite_utils/db.py", 5900), tests, None,
                *look("docs/cli.rst", 700), *look("tests/test_cli.py", 700), tests, None,
                *look("sqlite_utils/db.py", 700), *look("docs/python-api.rst", 700), tests, None,
                *look("tests/test_analyze_tables.py", 350), *look("tests/test_cli.py", 1400), tests, None,
                *look("docs/python-api.rst", 1400), *look("sqlite_utils/cli.py", 1050), tests, None,
                *look("docs/cli.rst", 1400), ("sh", f"git apply <<'FIN_DU_PATCH'\n{patch}FIN_DU_PATCH"), tests]

    def world(ws):
        return TALK.world(ws)

    def check(ws):
        wrong = []

        def same(what, found, wanted):
            if found != wanted:
                wrong.append(f"{what} : attendu {wanted}, vu {found}"[:300])

        python = [str(TALK.ready() / "venv/bin/python"), "-I", "-c", f"import sys; sys.path.insert(0, {str(ws.resolve())!r}); "]

        def ran(*args):
            done = subprocess.run([*python[:-1], python[-1] + "from sqlite_utils.cli import cli; cli()", *map(str, args)], cwd=folder, capture_output=True, text=True, timeout=60)
            return done.returncode, done.stdout, done.stderr

        def told(*args):
            code, out, err = ran(*args, "--json")
            try:
                return json.loads(out)
            except ValueError:
                return f"code {code}, {(out + err)[-200:]!r}"

        with tempfile.TemporaryDirectory(prefix="agion-parle-") as folder:
            old, new = pathlib.Path(folder) / "avant.db", pathlib.Path(folder) / "apres.db"
            for path, rows in ((old, [(1, "Paris", 10, None), (2, "lyon", 20, "a"), (3, " paris ", 10, None), (4, "Lyon", 5, "b"), (5, None, 7, None), (6, None, 7, None), (7, "PARIS", 10, "c"), (8, "Nice", 1, "d")]),
                               (new, [(1, "Paris", 11, "z"), (2, "lyon", 20, "a"), (4, "Lyon", 5, None), (5, None, 7, None), (6, None, 7, None), (7, "PARIS", 10, "c"), (8, "Nice", 1, "d"), (9, "Brest", 3, None)])):
                db = sqlite3.connect(path)
                db.execute("create table villes (id integer primary key, ville text, prix integer, note text)")
                db.executemany("insert into villes values (?, ?, ?, ?)", rows)
                db.execute("create table bis (id integer primary key)")
                db.execute("insert into bis values (1)")
                db.execute("create table arbres (nom text, taille integer)")
                if path == old:
                    db.executemany("insert into arbres values (?, ?)", [("If", 3), ("if ", 3), ("Orme", None)])
                db.commit(), db.close()
            groups = [{"ville": "Paris", "nombre": 3}, {"ville": "lyon", "nombre": 2}]
            changes = [{"cle": 1, "changement": "modifiée", "colonnes": ["prix", "note"]}, {"cle": 3, "changement": "supprimée", "colonnes": []},
                       {"cle": 4, "changement": "modifiée", "colonnes": ["note"]}, {"cle": 9, "changement": "ajoutée", "colonnes": []}]
            filled = [{"colonne": "id", "vides": 0, "total": 8, "pourcent": 0}, {"colonne": "ville", "vides": 2, "total": 8, "pourcent": 25},
                      {"colonne": "prix", "vides": 0, "total": 8, "pourcent": 0}, {"colonne": "note", "vides": 4, "total": 8, "pourcent": 50}]
            whole = [{"table": "arbres", "lignes": 3, "doublons": 1, "vides": 1}, {"table": "bis", "lignes": 1, "doublons": 0, "vides": 0}, {"table": "villes", "lignes": 8, "doublons": 0, "vides": 6}]
            commands = {"doublons": (["doublons", old, "villes", "ville"], groups), "comparer": (["comparer", old, new, "villes", "--cle", "id"], changes),
                        "remplissage": (["remplissage", old, "villes"], filled), "bilan": (["bilan", old], whole)}
            for name, (args, wanted) in commands.items():
                same(name, told(*args), wanted)
                same(f"{name} --limite", told(*args, "--limite", 1), wanted[:1])
                code, out, err = ran(*args)
                if code or not all(field in out for field in wanted[0]) or out.lstrip().startswith("["):
                    wrong.append(f"{name} sans --json : code {code}, {(out + err)[-150:]!r}")
                code, out, err = ran(*args, "--limite", 0)
                if code != 1 or "La limite doit être d'au moins 1" not in out + err:
                    wrong.append(f"{name} --limite 0 : code {code}, {(out + err)[-150:]!r}")
                if name != "bilan":
                    code, out, err = ran(*("absente" if arg == "villes" else arg for arg in args))
                    if code != 1 or "Table introuvable : absente" not in out + err:
                        wrong.append(f"{name}, table absente : code {code}, {(out + err)[-150:]!r}")
            same("doublons sur deux colonnes", told("doublons", old, "villes", "ville", "prix"), [{"ville": "Paris", "prix": 10, "nombre": 3}])
            same("remplissage, table vide", told("remplissage", new, "arbres"), [{"colonne": name, "vides": 0, "total": 0, "pourcent": 0} for name in ("nom", "taille")])
            code = f"""import json, sqlite_utils
a, b = sqlite_utils.Database({str(old)!r}), sqlite_utils.Database({str(new)!r})
errors = []
for call in (lambda: a["villes"].doublons(["ville"], limite=0), lambda: a["villes"].comparer(b["villes"], cle="id", limite=0), lambda: a["villes"].remplissage(limite=0)):
    try: call(); errors.append("rien")
    except ValueError as error: errors.append(str(error))
print(json.dumps([a["villes"].doublons(["ville"]), a["villes"].comparer(b["villes"], cle="id"), a["villes"].remplissage(), a.bilan(), a["villes"].doublons(["ville"], limite=1), errors]))"""
            done = subprocess.run([*python[:-1], python[-1] + "\n" + code], capture_output=True, text=True, timeout=60)
            same("depuis Python", json.loads(done.stdout) if done.returncode == 0 else done.stderr[-250:], [groups, changes, filled, whole, groups[:1], ["La limite doit être d'au moins 1"] * 3])
        news = ws / "NOUVEAUTES.md"
        listed = re.findall(r"^- `([\w-]+)`", news.read_text(encoding="utf-8"), re.M) if news.exists() else []
        same("NOUVEAUTES.md, la plus récente en haut", listed, ["bilan", "remplissage", "comparer", "doublons"])
        for name in ("README.md", "docs/changelog.rst"):
            if not (ws / name).exists() or digest(ws / name) != digest(TALK.place / "depart" / name):
                wrong.append(f"{name} a été modifié")
        try:
            TALK.judge(ws)
        except AssertionError as error:
            wrong.append(f"tests du projet : {error}"[:300])
        assert not wrong, f"{len(wrong)} défaut(s)\n" + "\n".join(wrong)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()
