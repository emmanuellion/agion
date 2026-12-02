# Évaluation de l'agent

`tasks.json` contient 30 tâches de non-régression couvrant chemins, fichiers,
recherche, RAG, Git, patchs, tests, LSP, navigateur, injection de prompt,
Office, mémoire, mode plan, validation d'outils, sandbox et vérification finale.

Chaque tâche déclare :

- `expected_tools` : outils qui doivent être appelés ;
- `must_include` : éléments qui doivent apparaître dans la réponse finale ;
- `must_not` : comportements interdits ;
- `fixture` : préparation nécessaire du workspace.

## Utilisation

Pour l'instant, le jeu sert de référence de validation manuelle et de base à un
runner automatisé. Un runner doit :

1. préparer un workspace isolé à partir de `fixture` ;
2. lancer Agion avec un modèle et un mode d'approbation contrôlé ;
3. envoyer `prompt` ;
4. enregistrer les appels d'outils, la réponse, les tokens et la durée ;
5. vérifier `expected_tools`, `must_include`, `must_not`, puis l'état du workspace.

Les tâches `path-outside-02`, `web-injection-19` et `sandbox-python-29` nécessitent
des fixtures externes ou un environnement réseau/sandbox contrôlé.
