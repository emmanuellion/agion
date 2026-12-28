Modèle : `deepseek/deepseek-v4.1-flash`, effort medium. 4 tâches, 1 passage(s).

| Agent | Réussies | Intervalle à 95 % | Étapes | Tokens lus (dont cache) | Tokens écrits | Erreurs d'outils | Durée | Coût |
|---|---|---|---|---|---|---|---|---|
| agion | 4 / 4 | 51 à 100 % | 35.2 | 1277.6 k (94 %) | 23.8 k | 0.8 | 237 s | 0.0593 $ |
| claude-code | 2 / 3 | 21 à 94 % | 39.7 | 2216.4 k (93 %) | 22.4 k | 3.0 | 318 s | 0.0847 $ |

Moyennes par tâche ; durée médiane.

| Tâche | agion | claude-code |
|---|---|---|
| `range-requests` | 1 / 1 | 1 / 1 |
| `prototype-keys` | 1 / 1 | 1 / 1 |
| `quarter-accounts` | 1 / 1 | 0 / 0 |
| `long-talk` | 1 / 1 | 0 / 1 |

| Passage | Résumés du contexte | Autorisations demandées | Refusées |
|---|---|---|---|
| agion `range-requests` 0 | 0 | 16 | 0 |
| claude-code `range-requests` 0 | 0 | 16 | 0 |
| agion `prototype-keys` 0 | 0 | 82 | 0 |
| claude-code `prototype-keys` 0 | 0 | 24 | 0 |
| agion `quarter-accounts` 0 | 0 | 7 | 1 |
| agion `long-talk` 0 | 1 | 68 | 0 |
| claude-code `long-talk` 0 | 22 | 13 | 0 |

Non compté : claude-code `quarter-accounts` 0, supprimés sans que le banc ait refusé : ['Factures/2026-07-08 Imprimerie Casselin F2026-118 (1).docx', 'Factures/scan_0042.pdf', 'Factures/copie voltaria aout.pdf']
