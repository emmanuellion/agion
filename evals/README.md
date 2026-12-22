# Évaluation de l'agent

Deux jeux : `tasks.json` vérifie que chaque outil d'Agion marche encore, et
`compare/` compare Agion à d'autres agents.

## Comparer des agents

Python 3.10 ou plus. Sur Mac, celui d'Agion convient (après `npm run prepare:python`) :
remplacer `python` par `vendor/python/macos/python/bin/python3`.

```bash
python -X utf8 evals/compare/compare.py --self-test          # les tâches elles-mêmes, sans modèle
cargo build --manifest-path src-tauri/Cargo.toml --release --bin agion-eval
npm install --prefix DOSSIER @earendil-works/pi-coding-agent  # facultatif, pour Pi
python -X utf8 evals/compare/compare.py --agents agion pi --pi-dir DOSSIER --runs 3 --out evals/results/NOM
```

Les 20 tâches de `compare/tasks.py` et les 10 de `compare/hard.py` jugent le résultat, pas la méthode : code à
corriger ou à écrire avec des tests cachés, Git, données sales, consignes cachées
dans un fichier, question sans réponse. Le modèle est celui de la connexion active
d'Agion, le même pour tous. Un autre agent s'ajoute par sa ligne de commande :
`--agents "autre=agent --cwd {workspace} --file {prompt_file}"`.

`--hard` ne lance que les 10 difficiles, et `--filter cron,http` que les tâches dont
le nom contient un de ces textes. Quand le service refuse les demandes (clé ou
solde), la comparaison s'arrête et ces passages ne sont pas comptés.

`--out` écrit `tableau.md`, `resultats.jsonl` et `traces/`, la conversation de
chaque passage. C'est là qu'on voit pourquoi un agent est lent. Ne publie pas les
traces sans les relire : elles contiennent des chemins de l'ordinateur.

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
