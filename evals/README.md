# Évaluation de l'agent

`tasks.json` contient 30 tâches de non-régression couvrant chemins, fichiers,
recherche, RAG, Git, patchs, tests, LSP, navigateur, injection de prompt,
Office, mémoire, mode plan, validation d'outils, sandbox et vérification finale.

Chaque tâche déclare :

- `expected_tools` : outils qui doivent être appelés ;
- `must_include` : éléments qui doivent apparaître dans la réponse finale ;
- `must_not` : comportements interdits ;
- `fixture` : préparation nécessaire du workspace.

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
`--resource-dir`.

Le runner prépare un workspace temporaire, crée la fixture, exécute l'agent en
approbation automatique, vérifie `expected_tools`, `must_include`, `must_not`,
affiche un PASS/FAIL et renvoie un code de sortie non nul en cas d'échec.

Les tâches `path-outside-02`, `web-injection-19` et `sandbox-python-29` nécessitent
des fixtures externes ou un environnement réseau/sandbox contrôlé.
