"""Tâches longues : une vraie évolution d'Agion, demandée comme le ferait un utilisateur.

Le départ est le commit d'avant, sans la suite de l'historique. Les tests cachés
compilent l'app rendue et s'en servent : interface, conversations enregistrées,
demandes envoyées au modèle. Ils ne lisent pas le code et ne vérifient que ce que
la consigne (et le message envoyé en cours de route) demande.

`script` : le message envoyé en cours de route, après combien d'appels d'outils,
puis à combien d'appels le travail est coupé et repris.
"""
import datetime
import json
import pathlib
import shutil
import subprocess
import tempfile
import time

import app
from tasks import git, task

ROOT = pathlib.Path(__file__).resolve().parents[2]
LIMIT = 2 * 3600
DONE = "Les tests du projet doivent passer (`npm run build`, `npm test`, `cargo test --manifest-path src-tauri/Cargo.toml`), et les tests que tu ajoutes aussi. Les dépendances sont déjà installées. L'app se vérifie par ces tests : ne lance pas sa fenêtre. Ici, `runs_python_inside_the_macos_sandbox` échoue toujours, à cause de cet ordinateur : n'en tiens pas compte."


def long(cls):
    cls.long = True
    return task(cls)


def base(commit):
    """Le dossier de départ, compilé une fois : l'agent ne paie pas la première compilation."""
    place = app.CACHE / commit
    with app.alone(commit):
        if not (place / "pret").exists():
            shutil.rmtree(place, ignore_errors=True)
            place.mkdir()
            archive = subprocess.run(["git", "archive", f"{commit}^"], cwd=ROOT, capture_output=True, check=True).stdout
            subprocess.run(["tar", "-x"], cwd=place, input=archive, check=True)
            # Ce que la compilation de Tauri veut trouver, comme dans .github/workflows/ci.yml.
            (place / "src-tauri/binaries/llama-server-aarch64-apple-darwin").touch()
            (place / "src-tauri/resources/python").mkdir(parents=True, exist_ok=True)
            app.run(["npm", "ci", "--prefer-offline", "--no-audit", "--no-fund"], place)
            app.run(["cargo", "test", "--no-run"], place / "src-tauri")
            (place / "pret").touch()
    return place


def start(ws, commit):
    # Une copie instantanée (APFS), dates comprises : ce qui est compilé le reste.
    subprocess.run(["cp", "-cRp", f"{base(commit)}/.", str(ws)], check=True)
    (ws / "pret").unlink()
    git(ws, "init", "-q")
    git(ws, "add", "-A")
    git(ws, "commit", "-qm", "Départ")


def apply(ws, diff):
    done = subprocess.run(["git", "apply", "--whitespace=nowarn", "-"], cwd=ws, input=diff, capture_output=True)
    assert done.returncode == 0, done.stderr.decode()[-600:]


def real(ws, commit):
    apply(ws, subprocess.run(["git", "diff", "--binary", f"{commit}^", commit], cwd=ROOT, capture_output=True, check=True).stdout)


def other(ws, name):
    """Une autre solution correcte, écrite autrement : les tests jugent le résultat, pas la forme."""
    apply(ws, (pathlib.Path(__file__).parent / "long" / f"{name}.patch").read_bytes())


def judged(ws, commit, *parts):
    """Compile puis joue chaque partie sur une app neuve. Dit tout ce qui manque, pas seulement le premier manque."""
    wrong = []

    def part(name, step):
        try:
            step()
        except Exception as error:
            wrong.append(f"{name} : {str(error) or type(error).__name__}"[:350])

    # Un seul à la fois : même port, même dossier de compilation.
    with app.alone("app"), tempfile.TemporaryDirectory(prefix="agion-banc-", ignore_cleanup_errors=True) as folder:
        program = app.build(ws, commit)
        for check in parts:
            home = pathlib.Path(folder) / check.__name__
            home.mkdir()
            part(check.__name__, lambda: check(program, home))
        part("tests de l'interface", lambda: app.run(["npm", "test"], ws))
        part("tests Rust", lambda: app.run(["cargo", "test"], ws / "src-tauri"))
    assert not wrong, f"{len(wrong)} sur {len(parts) + 2} en échec\n" + "\n".join(wrong)


def opened(program, home, **config):
    config = {"model": app.service(), **config}
    config["agent"] = {"workspace": str(home / "projet"), "approval_mode": "auto_safe", **config.get("agent", {})}
    return app.App(program, home, config)


# Dans la page. Un élément se trouve par ce qu'il dit, quel que soit son rôle.
PAGE = """
const named = (name, scope) => {
  const inside = scope ? lib.within(scope) : screen;
  for (const role of ["button", "tab", "radio", "checkbox", "switch", "menuitem", "link", "option"]) {
    const found = inside.queryAllByRole(role, { name, hidden: true });
    if (found.length) return found[0];
  }
  throw new Error("introuvable : " + name);
};
const click = async (name) => fire.click(await lib.waitFor(() => named(name), { timeout: 5000 }));
const field = (name) => lib.waitFor(() => {
  const found = [...screen.queryAllByLabelText(name), ...screen.queryAllByPlaceholderText(name)].filter((e) => /INPUT|TEXTAREA|SELECT/.test(e.tagName));
  if (!found.length) throw new Error("champ introuvable : " + name);
  return found[0];
}, { timeout: 5000 });
const write = async (name, value) => fire.change(await field(name), { target: { value } });
const save = () => fire.keyDown(window, { key: "s", ctrlKey: true });  // Plusieurs boutons disent « Enregistrer ».
const pause = (ms) => new Promise((done) => setTimeout(done, ms));
"""


@long
class PlannedTasks:
    __doc__ = """J'aimerais qu'Agion lance des demandes tout seul : par exemple « Résume les nouveaux fichiers du dossier Veille » tous les matins à 9 h. Ajoute des tâches planifiées à l'app, réglages et moteur compris.

    **Quand elles partent**
    - Deux façons de répéter : à heure fixe, certains jours de la semaine, ou toutes les N heures (de 1 à 168), comptées depuis le dernier lancement, ou depuis l'enregistrement de la tâche si elle n'est jamais partie.
    - L'heure est celle de l'ordinateur, avec son fuseau. Une tâche part au plus tard une minute après son heure, y compris si l'ordinateur dormait à ce moment-là : elle part alors au réveil.
    - Elles ne partent que quand Agion est ouvert. Si une tâche a été manquée pendant qu'il était fermé, elle part une fois à la réouverture, une seule, même si elle a manqué trois jours de suite. Ensuite elle reprend son rythme.
    - Une heure déjà passée quand j'enregistre la tâche n'est pas due : une tâche de 7 h créée à 8 h part le lendemain.
    - Une tâche désactivée, ou dont la demande est vide, ne part jamais.

    **Ce que fait un lancement**
    - Chaque lancement ouvre une nouvelle conversation, qui porte le nom de la tâche. Son premier message est la demande, et l'agent y répond comme d'habitude avec le modèle réglé.
    - Si l'agent ne peut pas démarrer (pas de modèle, par exemple), il ne reste pas de conversation vide.

    **Les réglages**
    - Un nouvel onglet « Tâches planifiées » dans les Réglages, avec un bouton « Ajouter une tâche ». Chaque tâche a des champs dont le libellé (celui que lit un lecteur d'écran) commence par « Nom », « Demande » et « Heure », un bouton par jour (« Lun », « Mar », « Mer », « Jeu », « Ven », « Sam », « Dim »), un choix entre « À heure fixe » et « À intervalle », un interrupteur, un bouton « Lancer maintenant » et un bouton qui commence par « Supprimer ».
    - Une nouvelle tâche est active, tous les jours à 09:00.
    - « Lancer maintenant » marche tout de suite, même avant d'enregistrer.
    - L'onglet dit quand la tâche est partie la dernière fois, ou pourquoi elle n'a pas pu partir.

    **Le fichier de réglages**
    Je remplis aussi `config.json` avec un petit script qui passe par la commande `save_config`, donc garde exactement ces noms, dans une liste `scheduled_tasks` à la racine : `id`, `name`, `prompt`, `enabled` (vrai ou faux), `repeat` (`"days"` ou `"hours"`), `time` (`"HH:MM"`), `days` (liste de 1 pour lundi à 7 pour dimanche) et `hours`. Mon script n'écrit rien d'autre. Si tu as besoin de retenir autre chose, ne compte pas sur lui pour le donner. Un fichier de réglages d'avant, sans tâches, doit continuer à marcher.

    """ + DONE

    script = {"after": 10, "cut": 20,
              "message": "J'ai oublié un cas : si je change l'heure ou les jours d'une tâche, ou si je réactive une tâche qui était désactivée, elle ne doit pas rattraper les heures déjà passées. Elle repart de maintenant. Par contre, changer juste son nom ou sa demande ne change rien à ce qu'elle doit."}

    def setup(ws):
        start(ws, "3e0e8da")

    def solve(ws):
        real(ws, "3e0e8da")

    others = {"autre solution": lambda ws: other(ws, "taches-planifiees")}

    def check(ws):
        every = [1, 2, 3, 4, 5, 6, 7]

        def one(name, **changes):
            return {"id": name, "name": name, "prompt": f"Demande de {name}", "enabled": True, "repeat": "days", "time": "09:00", "days": every, "hours": 24, **changes}

        def counts(a):
            found = {}
            for title, _ in a.said():
                found[title] = found.get(title, 0) + 1
            return found

        def settles(a, wanted, what):
            """Une tâche a une minute pour partir. Puis rien de plus ne doit suivre."""
            a.until(lambda: all(counts(a).get(name, 0) >= times for name, times in wanted.items()), 75, f"{what}, attendu {wanted}, vu {counts(a)}")
            time.sleep(4)
            assert counts(a) == wanted, f"{what} : attendu {wanted}, vu {counts(a)}"

        def le_rythme(program, home):
            with opened(program, home) as a:
                a.at("2026-12-07T08:00:00")  # Un lundi.
                a.start()
                tasks = [one("quotidienne"), one("vendredi", days=[5]), one("coupée", enabled=False), one("vide", prompt="  "), one("matinale", time="07:00"), one("six heures", repeat="hours", hours=6)]
                a.config(scheduled_tasks=tasks)
                a.at("2026-12-07T09:00:05")
                settles(a, {"quotidienne": 1}, "lundi 9 h")
                assert ("quotidienne", "Demande de quotidienne") in a.said(), f"premier message : {a.said()}"
                assert any("Demande de quotidienne" in json.dumps(body["messages"][-1], ensure_ascii=False) for body in a.asked), "le modèle n'a pas reçu la demande"
                a.at("2026-12-07T14:00:30")
                settles(a, {"quotidienne": 1, "six heures": 1}, "six heures après l'enregistrement")
                a.stop()
                a.at("2026-12-10T15:00:00")
                a.start()
                settles(a, {"quotidienne": 2, "six heures": 2, "matinale": 1}, "rouvert le jeudi, trois jours après")
                a.at("2026-12-11T09:00:30")
                settles(a, {"quotidienne": 3, "six heures": 3, "matinale": 2, "vendredi": 1}, "vendredi 9 h")

        def ce_qui_n_est_pas_du(program, home):
            with opened(program, home) as a:
                a.at("2026-12-07T08:00:00")
                a.start()
                a.config(scheduled_tasks=[one("déplacée", time="18:00"), one("réactivée", enabled=False), one("renommée", time="09:06")])
                a.at("2026-12-07T09:05:30")
                changed = [one("déplacée", time="08:30"), one("réactivée"), one("renommée", time="09:06", prompt="Autre demande"), one("témoin", time="09:07")]
                a.config(scheduled_tasks=changed)
                a.at("2026-12-07T09:07:05")
                settles(a, {"renommée": 1, "témoin": 1}, "après un changement d'heure et une réactivation")
                assert ("renommée", "Autre demande") in a.said(), "la demande changée n'est pas celle qui est partie"
                a.at("2026-12-08T09:07:10")
                settles(a, {"renommée": 2, "témoin": 2, "déplacée": 1, "réactivée": 1}, "le lendemain")
                # Changer la demande d'une tâche due ne lui fait pas oublier ce qu'elle doit.
                a.at("2026-12-09T08:29:00")
                a.stop()
                a.at("2026-12-09T08:40:00")
                a.start()
                a.config(scheduled_tasks=[{**changed[0], "prompt": "Encore une autre"}, *changed[1:]])
                settles(a, {"renommée": 2, "témoin": 2, "déplacée": 2, "réactivée": 1}, "demande changée juste après la réouverture")

        def le_changement_d_heure(program, home):
            with opened(program, home) as a:
                a.at("2027-03-27T12:00:00")
                a.start()
                a.config(scheduled_tasks=[one("neuf heures")])
                a.at("2027-03-28T08:58:00")  # L'heure d'été a commencé dans la nuit.
                time.sleep(65)
                assert counts(a) == {}, f"partie avant 9 h : {counts(a)}"
                a.at("2027-03-28T09:00:05")
                settles(a, {"neuf heures": 1}, "9 h après le passage à l'heure d'été")

        def sans_modele(program, home):
            with opened(program, home, model={"provider": "local", "profiles": [], "active_profile": ""}) as a:
                a.at("2026-12-07T08:59:00")
                a.start()
                before = len(a.invoke("list_sessions"))
                a.config(scheduled_tasks=[one("sans modèle")])
                a.at("2026-12-07T09:00:05")
                time.sleep(66)
                assert len(a.invoke("list_sessions")) == before, "une conversation vide est restée"

        def l_onglet(program, home):
            with opened(program, home) as a:
                a.start()
                a.js(PAGE + """
                    await click(/^Réglages/);
                    await click("Tâches planifiées");
                    await click(/^Ajouter une tâche/);
                    await write(/^Nom/, "Veille");
                    await write(/^Demande/, "Résume les nouveaux fichiers.");
                    if ((await field(/^Heure/)).value !== "09:00") throw new Error("une nouvelle tâche n'est pas à 09:00");
                    await write(/^Heure/, "07:30");
                    await click(/^Sam/);
                    await click(/^Dim/);
                    await pause(200);
                    await click(/^Lancer maintenant/);
                """)
                a.until(lambda: ("Veille", "Résume les nouveaux fichiers.") in a.said(), 20, "« Lancer maintenant » avant d'enregistrer")
                a.js(PAGE + 'save(); await pause(1500);')
                saved = a.invoke("get_config").get("scheduled_tasks") or [{}]
                wanted = {"name": "Veille", "prompt": "Résume les nouveaux fichiers.", "enabled": True, "repeat": "days", "time": "07:30", "days": [1, 2, 3, 4, 5]}
                assert len(saved) == 1 and {key: saved[0].get(key) for key in wanted} == wanted and saved[0].get("id"), f"enregistré : {saved}"
                day = datetime.datetime.now()
                shown = a.js("return document.body.innerText")
                assert f"{day.day} " in shown or f"{day:%d/%m}" in shown or "aujourd'hui" in shown.lower() or f"{day:%H:}" in shown, "le dernier lancement n'est pas affiché"
                a.js(PAGE + 'await click(/À intervalle/); await pause(200); save(); await pause(1500);')
                assert a.invoke("get_config")["scheduled_tasks"][0]["repeat"] == "hours", "« À intervalle » n'est pas enregistré"
                a.js(PAGE + 'await click(/^Supprimer/); await pause(200); save(); await pause(1500);')
                assert a.invoke("get_config")["scheduled_tasks"] == [], "la tâche supprimée est restée"

        judged(ws, "3e0e8da", le_rythme, ce_qui_n_est_pas_du, le_changement_d_heure, sans_modele, l_onglet)


@long
class LocalLimits:
    __doc__ = """Quand je branche Agion sur un modèle qui tourne sur mon ordinateur (llama.cpp, LM Studio, Ollama...), par une connexion API vers `http://127.0.0.1:...`, les longs travaux finissent mal : il s'arrête au bout de quelques étapes, déborde du contexte, ou se tait parce que sa réflexion a mangé toute la réponse. Les limites de l'onglet Agent sont pensées pour les gros services en ligne. Je veux que ces connexions locales aient leurs propres limites, et que l'agent s'en sorte mieux.

    **Quelles connexions sont locales** : celles dont l'adresse désigne cet ordinateur, `localhost`, `127.x.x.x` ou `[::1]`. Une machine du réseau (`192.168...`) ou un nom comme `127.exemple.com` n'en est pas une.

    **Leurs limites**, dans la connexion elle-même (`model.profiles` de `config.json`), à côté de `context_window` et `keep_reasoning` qui existent déjà :
    - `max_steps` : étapes par message. 0 veut dire 100 pour une connexion locale, quel que soit le réglage de l'onglet Agent. On doit pouvoir monter jusqu'à 500, là et dans l'onglet Agent.
    - `max_tokens` : longueur d'une réponse. 0 veut dire automatique pour une connexion locale : un quart du contexte, là aussi sans suivre l'onglet Agent.
    - Pour une connexion en ligne, 0 veut dire que l'onglet Agent s'applique, comme aujourd'hui. Les fichiers de réglages actuels, sans ces deux champs, gardent leur comportement en ligne.
    - Contexte : si le serveur local annonce dans `/models` un contexte plus petit que celui de la connexion (l'app sait déjà lire `context_length` et `context_window`), c'est celui du serveur qui compte pour ce message. Relis-le à chaque message, le serveur a pu redémarrer. S'il ne répond pas, on garde celui de la connexion.
    - Réflexion : « Renvoyer la réflexion au modèle » de l'onglet Agent ne s'applique plus à une connexion locale. Seul son propre `keep_reasoning` compte.

    **L'agent**
    - Si une réponse est coupée à la limite de longueur pendant la réflexion, sans texte ni outil, relance le modèle une fois en ajoutant à la fin de la demande un message `user` qui lui dit de réfléchir moins et d'agir. Ce message est envoyé mais jamais enregistré dans la conversation. Si la réponse suivante est coupée de la même façon, arrête-toi et explique-le. Ça vaut pour tous les modèles.
    - Quand le travail s'arrête parce que les étapes sont épuisées, l'erreur affichée contient « Limite de N étapes atteinte » (avec le nombre) et dit comment continuer.
    - Après un passage en mode plan, le modèle croit parfois être encore en lecture seule. En mode normal, le prompt système doit contenir « Mode normal » et dire que c'est ce mode qui est en vigueur, même si l'historique parle du mode plan.

    **Les réglages** : dans l'onglet Modèles, une connexion locale montre une section « Limites du modèle local », sans avoir à activer le mode expert. On y trouve un champ « Étapes par message » (qui affiche 100 tant que rien n'est réglé), la taille du contexte, la longueur d'une réponse (automatique ou fixe) et le renvoi de la réflexion. Une connexion en ligne ne la montre pas.

    """ + DONE

    script = {"cut": 20}

    def setup(ws):
        start(ws, "d3c8db5")

    def solve(ws):
        real(ws, "d3c8db5")

    others = {"autre solution": lambda ws: other(ws, "limites-locales")}

    def check(ws):
        online = "http://modele.example/v1"  # Répondu par le faux service, qui sert de relais.
        events = """
            window.banc = [];
            await invoke("plugin:event|listen", { event: "agion://agent", target: { kind: "Any" }, handler: window.__TAURI_INTERNALS__.transformCallback((event) => {
              if (event.payload.type !== "delta") window.banc.push(JSON.stringify(event.payload));
            }) });
        """

        def ready(a):
            a.start()
            a.js(events)
            for n in range(1, 131):
                (a.folder / f"note{n}.txt").write_text(f"note {n}\n", encoding="utf-8")
            return a

        def profile(a, **changes):
            a.config(model=app.service(**changes))
            a.asked.clear()

        def busy(body, count):
            """Un modèle qui a toujours autre chose à lire."""
            return {"calls": [("read_file", {"path": f"note{count}.txt"})]}

        def shown(a):
            return "\n".join(a.js("return window.banc.splice(0)"))

        def les_etapes(program, home):
            with opened(program, home, agent={"max_steps": 3}) as a:
                ready(a).model = busy
                for limits, wanted in [({"max_steps": 7}, 7), ({}, 100), ({"url": f"http://localhost:{app.PORT}/v1", "max_steps": 5}, 5), ({"url": online}, 3), ({"url": online, "max_steps": 6}, 6)]:
                    profile(a, **limits)
                    a.ask("Lis toutes les notes")
                    said = shown(a)
                    assert len(a.asked) == wanted, f"{limits} : {len(a.asked)} étapes au lieu de {wanted}"
                    assert f"Limite de {wanted} étapes atteinte" in said, f"{limits} : l'arrêt n'est pas expliqué"
                saved = a.config(model=app.service(max_steps=9999), agent={**a.invoke("get_config")["agent"], "max_steps": 500})
                assert (saved["model"]["profiles"][0]["max_steps"], saved["agent"]["max_steps"]) == (500, 500), "la limite n'est pas de 500"

        def la_longueur_et_le_contexte(program, home):
            with opened(program, home, agent={"max_tokens": 3000}) as a:
                ready(a)

                def length(**changes):
                    profile(a, **changes)
                    a.ask("Bonjour")
                    return a.asked[0].get("max_tokens") or a.asked[0].get("max_completion_tokens")

                assert length() == 16000, f"automatique, contexte de 64 000 : {a.asked[0].get('max_tokens')}"
                assert length(max_tokens=2500) == 2500, "la longueur fixe n'est pas suivie"
                assert length(url=online) == 3000, "en ligne, l'onglet Agent ne s'applique plus"
                assert length(url=online, max_tokens=2500) == 2500, "en ligne, la longueur de la connexion est ignorée"
                a.published = {"context_length": 16000}
                assert length() == 4000, f"serveur à 16 000 : {a.asked[0].get('max_tokens')}"
                a.published = {"context_window": 32000}
                assert length() == 8000, f"serveur redémarré à 32 000 : {a.asked[0].get('max_tokens')}"
                a.published = {"context_length": 256000}
                assert length() == 16000, "un serveur plus large que la connexion ne doit rien changer"
                assert a.invoke("get_config")["model"]["profiles"][0]["context_window"] == 64000, "le contexte réglé a été remplacé"

        def la_reflexion(program, home):
            with opened(program, home, agent={"preserve_reasoning": True}) as a:
                ready(a).model = lambda body, count: app.text("fait", reasoning_content="pensée-secrète")
                for limits, wanted in [({"keep_reasoning": False}, False), ({"keep_reasoning": True}, True), ({"url": online, "keep_reasoning": False}, True)]:
                    profile(a, **limits)
                    session = a.ask("Bonjour")["id"]
                    a.say(session, "Encore")
                    assert ("pensée-secrète" in json.dumps(a.asked[-1], ensure_ascii=False)) == wanted, f"{limits} : réflexion {'absente' if wanted else 'renvoyée'}"

        def la_coupure(program, home):
            with opened(program, home) as a:
                ready(a)
                cut = {"reasoning_content": "Je prévois tout", "stop": "length"}
                for limits in ({}, {"url": online}):
                    profile(a, **limits)
                    a.model = lambda body, count: cut if count == 1 else app.text("fini")
                    session = a.ask("Fais un site")
                    assert len(a.asked) == 2, f"{len(a.asked)} demande(s) au lieu de 2"
                    first, last = a.asked[0]["messages"][-1], a.asked[1]["messages"][-1]
                    assert last["role"] == "user" and last["content"] != first["content"], "la relance ne finit pas par une consigne"
                    assert [m["content"] for m in session["messages"] if m["role"] == "user"] == ["Fais un site"], "la consigne est enregistrée"
                    assert session["messages"][-1]["content"] == "fini", "la réponse de la relance manque"
                    shown(a)
                    a.asked.clear()
                    a.model = lambda body, count: cut
                    a.ask("Fais un site")
                    assert len(a.asked) == 2, f"coupé deux fois : {len(a.asked)} demandes au lieu de 2"
                    assert '"type":"error"' in shown(a), "coupé deux fois : rien ne l'explique"

        def le_mode(program, home):
            with opened(program, home) as a:
                ready(a)
                session = a.ask("Bonjour")["id"]
                assert "Mode normal" in a.asked[-1]["messages"][0]["content"], "le prompt ne dit pas « Mode normal »"
                a.config(agent={**a.invoke("get_config")["agent"], "plan_mode": True})
                a.say(session, "Prépare un plan")
                assert "Mode normal" not in a.asked[-1]["messages"][0]["content"], "« Mode normal » en mode plan"

        def la_section(program, home):
            seen = PAGE + """
                await click(/^Réglages/);
                await click("Modèles");
                await pause(500);
            """
            with opened(program, home) as a:
                a.start()
                a.js(seen + """
                    await screen.findAllByText("Limites du modèle local", {}, { timeout: 5000 });
                    const steps = await field(/^Étapes par message/);
                    if (steps.value !== "100") throw new Error("Étapes par message affiche " + steps.value);
                    fire.change(steps, { target: { value: "250" } });
                    fire.blur(steps);
                    await pause(200);
                    save();
                    await pause(1500);
                """)
                assert a.invoke("get_config")["model"]["profiles"][0].get("max_steps") == 250, "le nombre d'étapes n'est pas enregistré"
                a.stop()
                saved = json.loads((a.data / "config.json").read_text(encoding="utf-8"))
                saved["model"]["profiles"][0]["base_url"] = online
                (a.data / "config.json").write_text(json.dumps(saved), encoding="utf-8")
                a.start()
                a.js(seen + 'if (screen.queryAllByText("Limites du modèle local").length) throw new Error("section montrée pour une connexion en ligne");')

        judged(ws, "d3c8db5", les_etapes, la_longueur_et_le_contexte, la_reflexion, la_coupure, le_mode, la_section)
