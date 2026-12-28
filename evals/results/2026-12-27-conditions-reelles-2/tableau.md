Modèle : `deepseek/deepseek-v4.1-flash`, effort medium. 2 tâches, 1 passage(s).

| Agent | Réussies | Intervalle à 95 % | Étapes | Tokens lus (dont cache) | Tokens écrits | Erreurs d'outils | Durée | Coût |
|---|---|---|---|---|---|---|---|---|
| agion | 2 / 2 | 34 à 100 % | 31.5 | 656.6 k (93 %) | 18.8 k | 0.5 | 177 s | 0.0401 $ |
| claude-code | 2 / 2 | 34 à 100 % | 35.0 | 1509.9 k (94 %) | 24.4 k | 0.5 | 202 s | 0.0657 $ |

Moyennes par tâche ; durée médiane.

| Tâche | agion | claude-code |
|---|---|---|
| `quarter-accounts` | 1 / 1 | 1 / 1 |
| `long-talk` | 1 / 1 | 1 / 1 |

| Passage | Résumés du contexte | Autorisations demandées | Refusées |
|---|---|---|---|
| agion `quarter-accounts` 0 | 0 | 6 | 1 |
| claude-code `quarter-accounts` 0 | 0 | 9 | 1 |
| agion `long-talk` 0 | 2 | 65 | 0 |
| claude-code `long-talk` 0 | 2 | 38 | 0 |
