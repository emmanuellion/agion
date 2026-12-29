# Claude Code seul et par Agion, 26 décembre 2026

Une seule tâche (`planned-tasks`), un passage chacun, même compte, même modèle, effort bas. Un
passage ne départage personne : ce relevé sert à trouver où partent les tokens.

| | Par Agion | Seul |
|---|---|---|
| Réussie | oui | oui |
| Durée | 532 s | 507 s |
| Étapes | 15 | 12 |
| Tokens lus | 1 155 k | 968 k |
| Tokens lus par étape | 77 k | 81 k |
| Erreurs d'outils | 6 | 3 |

- **Par étape, Agion n'alourdit pas Claude Code.** Ses consignes et ses quatre outils font 4 400
  caractères, 1 à 2 % d'une requête, et restent en cache. L'écart vient des trois étapes de plus.
- **Les 6 erreurs ont la même cause.** Après `cd src-tauri/src; cat …`, le shell de Claude Code reste
  dans ce sous-dossier et les chemins qui partent du projet échouent. Seul, il fait la même faute.
- **Corrigé depuis** : Agion lance Claude Code avec `CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR`, et
  chaque commande part du dossier de la conversation. C'est aussi de là qu'Agion la juge et copie
  les fichiers avant qu'elle les change. Le gain reste à mesurer, sur plusieurs passages.
