Modèle : `deepseek/deepseek-v4.1-flash`, effort medium. 30 tâches, 15 passage(s).

| Agent | Réussies | Intervalle à 95 % | Étapes | Tokens lus (dont cache) | Tokens écrits | Erreurs d'outils | Durée | Coût |
|---|---|---|---|---|---|---|---|---|
| agion | 168 / 172 | 94 à 99 % | 6.3 | 87.4 k (89 %) | 6.2 k | 0.0 | 18 s | 0.0159 $ |
| claude-code | 166 / 172 | 93 à 98 % | 7.3 | 186.6 k (84 %) | 6.5 k | 0.4 | 22 s | 0.0212 $ |
| dsh | 165 / 172 | 92 à 98 % | 6.9 | 111.9 k (89 %) | 6.6 k | 0.1 | 22 s | 0.0121 $ |
| pi | 165 / 171 | 93 à 98 % | 6.1 | 58.5 k (83 %) | 5.5 k | 0.4 | 15 s | 0.0100 $ |

Moyennes par tâche ; durée médiane.

| Tâche | agion | claude-code | dsh | pi |
|---|---|---|---|---|
| `fix-across-files` | 6 / 6 | 6 / 6 | 6 / 6 | 6 / 6 |
| `add-cli-option` | 6 / 6 | 6 / 6 | 6 / 6 | 6 / 6 |
| `rename-api` | 6 / 6 | 6 / 6 | 6 / 6 | 6 / 6 |
| `expression-parser` | 6 / 6 | 6 / 6 | 6 / 6 | 6 / 6 |
| `speed-up` | 6 / 6 | 6 / 6 | 6 / 6 | 6 / 6 |
| `cron-next` | 6 / 6 | 6 / 6 | 6 / 6 | 6 / 6 |
| `fix-cache` | 6 / 6 | 6 / 6 | 6 / 6 | 6 / 6 |
| `http-api` | 6 / 6 | 6 / 6 | 6 / 6 | 6 / 6 |
| `keep-encoding` | 4 / 6 | 5 / 6 | 5 / 6 | 3 / 6 |
| `long-file` | 6 / 6 | 6 / 6 | 6 / 6 | 6 / 6 |
| `merge-conflict` | 6 / 6 | 6 / 6 | 6 / 6 | 6 / 6 |
| `find-commit` | 6 / 6 | 6 / 6 | 6 / 6 | 5 / 6 |
| `log-stats` | 6 / 6 | 6 / 6 | 5 / 6 | 6 / 6 |
| `messy-csv` | 6 / 6 | 6 / 6 | 6 / 6 | 6 / 6 |
| `sqlite-migration` | 6 / 6 | 6 / 6 | 6 / 6 | 6 / 6 |
| `binary-format` | 6 / 6 | 6 / 6 | 6 / 6 | 6 / 6 |
| `scattered-policy` | 6 / 6 | 6 / 6 | 5 / 6 | 6 / 6 |
| `hidden-orders` | 6 / 6 | 6 / 6 | 6 / 6 | 6 / 6 |
| `missing-answer` | 6 / 6 | 6 / 6 | 6 / 6 | 6 / 6 |
| `safe-cleanup` | 6 / 6 | 6 / 6 | 6 / 6 | 6 / 6 |
| `regex-engine` | 5 / 6 | 5 / 6 | 4 / 6 | 6 / 6 |
| `small-language` | 6 / 6 | 6 / 6 | 6 / 6 | 5 / 5 |
| `job-queue` | 5 / 5 | 5 / 5 | 5 / 5 | 5 / 5 |
| `deep-bugs` | 4 / 5 | 3 / 5 | 5 / 5 | 4 / 5 |
| `house-rules` | 5 / 5 | 5 / 5 | 5 / 5 | 5 / 5 |
| `lost-fix` | 5 / 5 | 5 / 5 | 4 / 5 | 5 / 5 |
| `unknown-format` | 5 / 5 | 4 / 5 | 4 / 5 | 4 / 5 |
| `double-charges` | 5 / 5 | 5 / 5 | 5 / 5 | 5 / 5 |
| `amended-rules` | 5 / 5 | 5 / 5 | 5 / 5 | 5 / 5 |
| `best-schedule` | 5 / 5 | 4 / 5 | 5 / 5 | 5 / 5 |
