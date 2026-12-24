# Agion, Claude Code, DeepSeek Harness et Pi, 23 décembre 2026

`evals/compare`, 30 tâches, `deepseek/deepseek-v4.1-flash` par CommandCode pour
les quatre agents, effort moyen, Windows 11, 4 tâches à la fois. Claude Code
2.1.356, DeepSeek Harness (dsh) 0.3.0-rc.4, Pi 1.11.0. Agion : `e9c177f` et
modifications non commitées. De 1 h 23 à 4 h 02, arrêté par le plafond de dépense
pendant le 6e passage : 687 passages.

| Agent | Réussies | Intervalle à 95 % | Coupées à 420 s |
|---|---|---|---|
| Agion | 168 / 172 | 94 à 99 % | 9 |
| Claude Code | 166 / 172 | 93 à 98 % | 6 |
| dsh | 165 / 172 | 92 à 98 % | 5 |
| Pi | 165 / 171 | 93 à 98 % | 4 |

Une tâche coupée compte comme réussie si les fichiers laissés sont justes.

Moyennes sur les 163 passages où les quatre agents ont donné leurs tokens :

| Agent | Étapes | Tokens lus | dont hors cache | Tokens écrits | Erreurs d'outils | Durée médiane | Coût |
|---|---|---|---|---|---|---|---|
| Agion | 6,7 | 92,2 k | 9,9 k | 6,5 k | 0,05 | 17 s | 0,0113 $ |
| Claude Code | 6,5 | 186,2 k | 30,1 k | 6,3 k | 0,38 | 21 s | 0,0175 $ |
| dsh | 6,3 | 81,9 k | 10,0 k | 4,6 k | 0,07 | 21 s | 0,0090 $ |
| Pi | 5,5 | 36,5 k | 8,2 k | 3,7 k | 0,35 | 14 s | 0,0070 $ |

- **Réussite** : pas de différence démontrée, les intervalles se recouvrent.
- **Coût d'Agion** : 0,64 fois Claude Code (intervalle à 95 % : 0,46 à 0,85),
  1,6 fois Pi (1,27 à 1,94), 1,25 fois dsh (0,94 à 1,55, donc non démontré).
- **D'où vient l'écart avec Pi** : environ 70 % vient de `job-queue`,
  `cron-next`, `small-language` et `house-rules`, où Agion écrit et vérifie plus.
- **Échecs d'Agion** : `keep-encoding` (2), `deep-bugs` (1), `regex-engine` (1,
  coupé). Les autres agents échouent aussi sur ces tâches, sauf dsh sur
  `deep-bugs` et Pi sur `regex-engine`.

## Limites

- Coupés par la limite de temps, Agion et Claude Code ne donnent pas leurs
  tokens, et Agion ne laisse aucune trace. La colonne Coût de `tableau.md` met à
  la place le prix du passage le plus cher déjà vu : préférer le tableau ci-dessus.
- Le tableau ci-dessus écarte donc des passages longs, surtout d'Agion : son coût
  réel est sans doute un peu plus haut. `regex-engine` n'y figure pas.
- Coûts calculés d'après les tokens, au tarif double (0,30 / 0,006 / 1,20 $ par
  million), pas lus sur la facture.
- `traces/` contient des chemins de l'ordinateur : à relire avant publication.
