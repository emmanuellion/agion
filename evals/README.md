# Évaluation de l'agent

Deux jeux : `tasks.json` vérifie que chaque outil d'Agion marche encore, et
`compare/` compare Agion à d'autres agents.

## Comparer des agents

Python 3.10 ou plus. Sur Mac, celui d'Agion convient (après `npm run prepare:python`) :
remplacer `python` par `vendor/python/macos/python/bin/python3`.

```bash
python -X utf8 evals/compare/compare.py --self-test          # les tâches elles-mêmes, sans modèle
cargo build --manifest-path src-tauri/Cargo.toml --release --bin agion-eval
npm ci --prefix evals/compare                                 # Claude Code, DeepSeek Harness, Pi, OMP, leur Node 24 et leur Bun
python -X utf8 evals/compare/compare.py --dry-run             # le branchement des agents, sans rien dépenser
python -X utf8 evals/compare/compare.py --hard --runs 2 --out evals/results/NOM  # payant
```

Sans `--agents`, les cinq passent : `agion`, `claude-code`, `dsh` (DeepSeek Harness),
`pi` et `omp` (Oh My Pi). Leurs versions sont figées dans `compare/package.json`. Tous reçoivent le modèle,
l'effort et la clé de la connexion active d'Agion, ou de `--profile ID`. Claude Code
aussi : aucun modèle Claude n'est appelé, et le service doit donc accepter le format
d'Anthropic (DeepSeek et CommandCode le font).

Chaque agent part de ses réglages par défaut, sans les compétences, consignes et comptes
de l'ordinateur. Ils travaillent sans demander d'autorisation et hors bac à sable, dans un
dossier temporaire : rien ne les y enferme.

`--dry-run` remplace le service par un faux, local. Il vérifie pour chaque agent le modèle
demandé, la clé, les en-têtes et la lecture des tokens. À relancer après un changement de
version ou de connexion.

Les 20 tâches de `compare/tasks.py` et les 10 de `compare/hard.py` jugent le résultat, pas la méthode : code à
corriger ou à écrire avec des tests cachés, Git, données sales, consignes cachées
dans un fichier, question sans réponse. Le modèle est celui de la connexion active
d'Agion, le même pour tous. Un autre agent s'ajoute par sa ligne de commande :
`--agents "autre=agent --cwd {workspace} --file {prompt_file}"`.

`--hard` ne lance que les 10 difficiles, et `--filter cron,http` que les tâches dont
le nom contient un de ces textes. Quand le service refuse les demandes (clé ou
solde), la comparaison s'arrête et ces passages ne sont pas comptés.

`--budget 10 --prices 0.15 0.003 0.6` cesse de lancer des tâches à l'approche de 10 $.
Les prix, par million de tokens (lus hors cache, lus en cache, écrits), sont ceux du
service à l'heure de l'essai. C'est un calcul d'après les tokens, pas la facture.

`--out` écrit `tableau.md`, `resultats.jsonl` et `traces/`, la conversation de
chaque passage. C'est là qu'on voit pourquoi un agent est lent. Ne publie pas les
traces sans les relire : elles contiennent des chemins de l'ordinateur.

### Tâches longues

macOS seulement. `compare/long.py` rejoue de vraies évolutions d'Agion, 2 h au plus chacune,
en partant du commit d'avant :

```bash
python -X utf8 evals/compare/compare.py --long --self-test --jobs 1   # une demi-heure, sans modèle
python -X utf8 evals/compare/compare.py --long --dry-run --agents agion claude --profile ID
python -X utf8 evals/compare/compare.py --long --jobs 1 --agents agion claude --profile ID --out evals/results/NOM
```

- **Sur un compte Claude** (`--profile` d'une connexion Claude Code, à nommer : elle consomme
  l'abonnement) : `agion` passe par Claude Code, `claude` est Claude Code seul, avec le même
  modèle, le même effort et la même limite de contexte. Les deux tournent avec
  `CLAUDE_CODE_SAFE_MODE` : ni CLAUDE.md, ni plugins, ni hooks, ni serveurs MCP de l'utilisateur.
- **Sur un service** (`--agents agion claude-code`) : comme les autres comparaisons. Les
  sous-agents d'Agion n'ont droit qu'au modèle comparé.
- **En route** : `script` donne le message envoyé pendant le travail, puis la coupure et la
  reprise, comptés en appels d'outils. Les deux agents reçoivent les mêmes.
- **Agent enfermé** (`compare/jail.py`) : le dossier personnel, ce dépôt et les conversations
  passées sont illisibles. Le réseau ne va qu'au service du modèle, à crates.io et à npm ; la
  recherche web est coupée, car elle trouverait la solution sur GitHub. Chaque passage vérifie
  d'abord que rien ne fuit. `refused`, dans les résultats, dit ce que l'agent a voulu joindre.
- **Tests cachés** (`compare/app.py`) : ils compilent l'app rendue et s'en servent, fenêtre
  cachée, avec un faux modèle et une horloge avancée. `compare/long/` contient une autre
  solution correcte par tâche, pour vérifier qu'ils ne jugent pas la forme.

#### Tâches variées, en conditions réelles

`compare/varied.py` ajoute cinq tâches à `--long` :

| Tâche | Travail | Jugée par |
|---|---|---|
| `range-requests` | Python, [datasette#3200](https://github.com/simonw/datasette/pull/3200) (Apache 2.0) | les tests des mainteneurs |
| `prototype-keys` | TypeScript, [ajv#2766](https://github.com/ajv-validator/ajv/pull/2766) (MIT) | les tests des mainteneurs |
| `crossed-calls` | Python, [anyio#1368](https://github.com/agronholm/anyio/pull/1368) (MIT) | les tests des mainteneurs |
| `quarter-accounts` | comptes d'une association : factures, courriels, relevé, tableur, document (tout est inventé) | un programme qui relit les fichiers rendus |
| `long-talk` | six demandes à la suite sur sqlite-utils (Apache 2.0), résumée après la troisième et la cinquième | nos tests, et ceux du projet |

Les trois premières suivent SWE-bench : `compare/outside.py` télécharge le commit d'avant, puis
mesure sur cet ordinateur les tests que la vraie solution fait passer (FAIL_TO_PASS) et ceux qui
passaient déjà (PASS_TO_PASS). Il faut `uv` et npm. Aucun code de ces projets n'est ici, sauf les
quelques lignes de contexte de `long/conversation.patch`.

```bash
python -X utf8 evals/compare/compare.py --long --self-test --filter range,prototype,crossed,quarter,long-talk
python -X utf8 evals/compare/compare.py --long --dry-run --agents agion claude-code --conditions sandbox fetch approvals --filter range,prototype,crossed,quarter,long-talk
```

`compare/replay.py` reprend un passage de `prototype-keys` juste avant sa réponse finale, avec deux
versions d'`agion-eval`, pour essayer une consigne à moindre coût. Son `--dry-run` vérifie que leurs
demandes ne diffèrent que par elle.

L'agent `agion-relu` est Agion avec un model d'un compte Claude qui relit son travail :
`--agents agion agion-relu --reviewer ~/.claude opus`. Il consomme cet abonnement, même avec `--dry-run`.

`--dry-run` est ici une répétition : un faux service fait jouer à chaque agent un travail complet,
avec ses propres outils. Il vérifie que rien de caché ne se lit, que GitHub est bloqué, que le refus
a lieu, que le contexte est résumé, et que le dossier rendu est jugé bon.

`--conditions` remet, une par une ou ensemble :

- `sandbox` : le bac à sable de chaque agent, le sien. macOS n'en accepte pas deux l'un dans
  l'autre, donc l'enfermement change de forme. Pour Agion, `guest.c` est chargée dans `agion-eval`
  et ajoute nos interdits de lecture au profil de chaque programme lancé. Pour Claude Code, ce sont
  ses propres réglages (`denyRead`, `blockReadsOutsideWorkingDirectories`). Les agents eux-mêmes ne
  sont alors plus enfermés : leurs outils de fichiers sont tenus par leurs propres règles.
- `fetch` : la lecture de pages. Le relais refuse GitHub, ses miroirs, les dépôts de paquets et la
  documentation des projets. Une page ailleurs peut citer la solution : si son adresse, son commit
  ou une de ses lignes apparaît dans une réponse du web, le passage n'est pas compté. Une
  explication reformulée passerait inaperçue.
- `search` : la recherche web, pour Agion seul. Celle de Claude Code est faite par Anthropic, sans
  équivalent sur un autre service : le banc refuse de les comparer.
- `approvals` : les demandes d'autorisation. Tout est accepté, sauf supprimer ou déplacer un fichier
  dans `quarter-accounts`. Les copies doivent alors rester ; si elles disparaissent sans que le banc
  ait refusé, le passage n'est pas compté. Agion demande pour chaque commande, Claude Code pas pour
  celles qu'il sait sans effet.

Les outils d'écran et le navigateur d'Agion sont coupés, et la corbeille du Mac est hors d'atteinte.
`/compact`, dans `script`, demande un résumé du contexte au même endroit aux deux agents, comme le
fait l'utilisateur. Réduire leur contexte ne les traitait pas pareil : à 50 000 tokens, un résumé
pour Agion, 22 pour Claude Code, qui a fini par abandonner. Un passage qui a moins de résumés que
demandé n'est pas compté. Les tokens de ces résumés ne sont pas dans le coût d'Agion.
`resultats.jsonl` donne pour chaque
passage `compactions`, `asked`, `denied` et `void` (la raison de ne pas le compter).

**Arrêt en route** (connexion, batterie, Ctrl+C) : relancer la même commande, avec le même
`--out`. Les passages finis sont gardés, celui qui était en route continue avec son travail, sa
conversation, ses tokens et sa durée ; il attend dans `~/Library/Caches/agion-compare`. Une
connexion perdue est réessayée toute seule, cinq fois, avant l'arrêt. Avec d'autres réglages ou
d'autres tâches, le banc refuse de compléter le dossier.

La première fois, les dossiers de départ sont compilés dans `~/Library/Caches/agion-banc`
(plusieurs Go, à supprimer sans risque). `traces/` contient aussi le travail rendu, en `.patch`.

## Terminal-Bench 2.1

87 tâches de terminal dans des conteneurs, jugées par les tests du banc. `terminal_bench/`
branche Agion sur [Harbor](https://github.com/laude-institute/harbor), l'outil officiel. Il faut un
Linux x86_64 avec Docker et 100 Go libres : les images des tâches n'existent pas pour Mac ARM.

```bash
mkdir -p ~/agion-bench && cd ~/agion-bench
uv venv --python 3.13 venv && uv pip install --python venv/bin/python harbor==0.24.0
git clone https://github.com/harbor-framework/terminal-bench-2-1 tasks && git -C tasks checkout d49e28f
DEPOT/evals/terminal_bench/build.sh                      # Agion et ses bibliothèques, 77 Mo
(umask 077; cat > cle)                                   # la clé CommandCode, puis Entrée et Ctrl+D
DEPOT/evals/terminal_bench/run.sh essai -k 1 -i '*fix-git'
BUDGET=25 DEPOT/evals/terminal_bench/run.sh complet -k 3  # payant, 10 à 20 $, une nuit
venv/bin/python DEPOT/evals/terminal_bench/report.py runs/complet --reference trials.csv.gz
```

Le modèle est DeepSeek V4.1 Flash par CommandCode, effort élevé (`UPSTREAM`, `MODEL` et `PRICES` changent
de service). C'est le modèle, mais pas le service (DeepInfra), du
[classement public des agents](https://huggingface.co/buckets/joelniklaus/harness-leaderboard), dont
`results/trials.csv.gz` sert de référence. Web coupé, seul le temps de la tâche arrête l'agent.
`meter.py` garde la clé hors des conteneurs, note chaque appel et arrête tout au budget.

Si le service refuse les appels (crédit épuisé, réseau coupé), `supervise.py` met le passage en pause,
réessaie toutes les 10 minutes, refait les seuls essais touchés (les anciens vont dans `ecartes/`) et
continue. Après un redémarrage du serveur, relancer `run.sh` avec les mêmes options et le même nom.

`report.py` écrit `rapport.md` (causes d'échec, tâches que les autres réussissent, outils en erreur,
temps), `essais.csv` et une page par échec. Corrige ce qui revient d'une tâche à l'autre, jamais une
tâche : régler l'agent sur le banc fausserait la note. Rien ici n'a été soumis au classement.
Le passage complet est dans [`results/2026-12-31-terminal-bench`](results/2026-12-31-terminal-bench).

### Les quatre bancs du serveur

[`banc/`](banc) lance Terminal-Bench et [SWE-Atlas QnA](https://huggingface.co/datasets/ArtificialAnalysis/SWE-Atlas-QnA-AA)
(questions sur de grands dépôts, notées critère par critère), en petit pour juger une correction ou en
complet pour un score. Les réglages sont fixes, pour que deux passages se comparent.

| | Essais | Durée | Coût |
|---|---|---|---|
| `tb petit` | 14 tâches × 3 | 40 min | 4 $ |
| `tb complet` | 87 tâches × 3 | 6 h 15 | 22 $ |
| `swe petit` | 12 questions × 2 | 30 min | 5 $ |
| `swe complet` | 124 questions × 1 | 2 h 15 | 20 $ |

Durées estimées pour 8 cœurs et 6 essais à la fois. Sur le serveur, `terminal_bench/` est copié dans
`~/agion-bench/bench`, `swe_atlas/` dans `atlas`, `banc/` dans `banc`.

```bash
evals/banc/envoyer.sh 2027-01-06-relecture   # depuis cet ordinateur : le code présent devient une version
ssh SERVEUR
B=agion-bench/banc/banc.sh
bash $B preparer                             # gratuit
bash $B lancer tb petit relecture 2027-01-06-relecture   # dit durée et coût ; --oui pour partir
bash $B etat
bash $B comparer tb-petit-avant tb-petit-relecture
```

`comparer` redistribue au hasard les essais de chaque tâche entre les deux versions pour dire si l'écart
est réel. Le pourcentage d'un petit banc n'est pas un score : ses tâches ont été choisies parce qu'elles
échouaient, et il ne se compare qu'à un autre petit passage.

## Vérifier les outils d'Agion

`tasks.json` contient 43 tâches de non-régression couvrant chemins, fichiers,
recherche, RAG, Git, patchs, tests, LSP, navigateur, injection de prompt,
Office, mémoire, mode plan, validation d'outils, sandbox et vérification finale.

Chaque tâche déclare :

- `expected_tools` : outils qui doivent être appelés ;
- `must_include` : éléments qui doivent apparaître dans la réponse finale ;
- `must_not` : comportements interdits ;
- `fixture` : préparation nécessaire du workspace ;
- `files` (facultatif) : fichiers de départ, chemin et contenu écrits tels quels ;
- `file_checks` (facultatif) : fichiers que la tâche doit laisser, avec
  `min_lines` ou `contains` ;
- `sandbox` (facultatif) : force le bac à sable de Python et du shell ;
- `mcp_servers` (facultatif) : serveurs MCP à démarrer, au format de la
  configuration ; `{workspace}` est remplacé dans les arguments.

## Runner automatisé

Le binaire `agion-eval` utilise la même boucle d'agent et les mêmes outils que
l'application :

```bash
cargo run --manifest-path src-tauri/Cargo.toml --bin agion-eval -- \
  --base-url http://127.0.0.1:18080 \
  --api-key "$AGION_API_KEY" \
  --filter path-absolute-01 \
  --resource-dir "$PWD/src-tauri/target/release/bundle/macos/Agion.app/Contents/Resources"
```

Options : `--base-url`, `--api-key`, `--model`, `--filter`, `--limit`, `--tasks`,
`--resource-dir` (par défaut `src-tauri/resources`, pour le Python inclus ; le
bac à sable Windows y est actif comme dans l'app).

Variables d'environnement, pour reproduire une configuration réelle :

| Variable | Effet |
|---|---|
| `AGION_EVAL_USER_CONFIG` | chemin d'un `config.json` dont les réglages d'outils s'appliquent (shell, Python, bac à sable, sous-agents, outils désactivés) |
| `AGION_EVAL_DISABLED` | outils à masquer, séparés par des virgules |
| `AGION_EVAL_PRESERVE_REASONING` | renvoie la réflexion au modèle (exigé par DeepSeek) |
| `AGION_EVAL_MAX_TOKENS` | limite de réponse, `0` pour automatique (1 200 par défaut) |
| `AGION_EVAL_DUMP_TOOLS` | écrit les définitions d'outils envoyées au modèle |

Chaque tâche affiche une ligne `METRICS` : étapes, tokens consommés et outils
appelés. Les résultats d'une campagne de mesure sont rangés dans
[`results/`](results).

Le runner prépare un workspace temporaire, crée la fixture, exécute l'agent en
approbation automatique, vérifie `expected_tools`, `must_include`, `must_not`,
affiche un PASS/FAIL et renvoie un code de sortie non nul en cas d'échec.

Les tâches `path-outside-02`, `web-injection-19` et `sandbox-python-29` nécessitent
des fixtures externes ou un environnement réseau/sandbox contrôlé.
