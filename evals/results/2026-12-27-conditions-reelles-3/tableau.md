Modèle : `deepseek/deepseek-v4.1-flash`, effort medium. 4 tâches, 2 passage(s).

| Agent | Réussies | Intervalle à 95 % | Étapes | Tokens lus (dont cache) | Tokens écrits | Erreurs d'outils | Durée | Coût |
|---|---|---|---|---|---|---|---|---|
| agion | 7 / 8 | 53 à 98 % | 39.5 | 1283.0 k (94 %) | 23.3 k | 1.1 | 229 s | 0.0570 $ |
| claude-code | 7 / 8 | 53 à 98 % | 34.6 | 1961.7 k (95 %) | 27.6 k | 2.5 | 306 s | 0.0718 $ |

Moyennes par tâche ; durée médiane.

| Tâche | agion | claude-code |
|---|---|---|
| `range-requests` | 2 / 2 | 2 / 2 |
| `prototype-keys` | 1 / 2 | 1 / 2 |
| `quarter-accounts` | 2 / 2 | 2 / 2 |
| `long-talk` | 2 / 2 | 2 / 2 |

| Passage | Résumés du contexte | Autorisations demandées | Refusées |
|---|---|---|---|
| agion `range-requests` 0 | 0 | 14 | 0 |
| claude-code `range-requests` 0 | 0 | 13 | 0 |
| agion `range-requests` 1 | 0 | 16 | 0 |
| claude-code `range-requests` 1 | 0 | 9 | 0 |
| agion `prototype-keys` 0 | 0 | 63 | 0 |
| claude-code `prototype-keys` 0 | 0 | 27 | 0 |
| agion `prototype-keys` 1 | 0 | 65 | 0 |
| claude-code `prototype-keys` 1 | 0 | 17 | 0 |
| agion `quarter-accounts` 0 | 0 | 8 | 1 |
| claude-code `quarter-accounts` 0 | 0 | 15 | 1 |
| agion `quarter-accounts` 1 | 0 | 8 | 3 |
| claude-code `quarter-accounts` 1 | 0 | 6 | 1 |
| agion `long-talk` 0 | 2 | 75 | 0 |
| claude-code `long-talk` 0 | 2 | 65 | 0 |
| agion `long-talk` 1 | 2 | 82 | 0 |
| claude-code `long-talk` 1 | 2 | 32 | 0 |
