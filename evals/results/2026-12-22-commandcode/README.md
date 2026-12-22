# Agion et Pi, tâches standard et difficiles, 22 décembre 2026

`evals/compare`, service CommandCode, Windows 11, effort moyen. « Allégé » : résultats
d'outils passés par `tools/lean.rs`. « Avant » : le même code sans cet allègement.

## DeepSeek V4.1 Flash

| 20 tâches standard, 3 passages | Réussies | Étapes | Tokens lus | Tokens écrits | Coût par tâche |
|---|---|---|---|---|---|
| Agion, avant | 60 / 60 | 5,3 | 46,4 k | 5,8 k | 0,0046 $ |
| Agion, allégé | 59 / 60 | 5,9 | 63,5 k | 4,1 k | 0,0036 $ |
| Pi | 60 / 60 | 4,9 | 35,9 k | 2,0 k | 0,0021 $ |

| 10 tâches difficiles, 2 passages | Réussies | Étapes | Tokens lus | Tokens écrits | Coût par tâche |
|---|---|---|---|---|---|
| Agion, avant | 18 / 20 | 11,7 | 396,7 k | 18,7 k | 0,0165 $ |
| Agion, allégé | 20 / 20 | 11,8 | 335,1 k | 18,5 k | 0,0158 $ |
| Pi | 16 / 20 | 10,8 | 301,5 k | 15,8 k | 0,0143 $ |

Un échec d'« avant » et un de Pi, sur `regex-engine`, viennent d'une consigne qui ne
citait pas la forme `{,n}`. Elle est corrigée depuis. Les écarts de réussite restent
compatibles avec le hasard.

- **Allègement** : pas d'effet démontré sur les tokens. Rapport allégé / avant sur les
  tâches standard : lus 1,07 (0,93 à 1,29), écrits 1,00 (0,91 à 1,09). Ce qui est relu
  vient surtout du cache, 200 fois moins cher que ce qui est écrit. `safe-cleanup` et
  `keep-encoding`, répétées 12 fois chacune : 24 / 24 allégé, 14 / 24 avant.
- **Écart avec Pi** : Agion écrit 1,6 fois plus, même sans `cron-next`, sa tâche la
  plus coûteuse.

## Réglages essayés, non retenus

- **Sans température ni top_p** : tokens écrits x 0,98 (0,84 à 1,13). Aucun effet.
- **Consigne « sois bref, vérifie une fois, puis termine »** : x 0,77 (0,65 à 0,92)
  sur les dix tâches qui ont servi à la choisir, mais x 0,91 (0,81 à 1,03) sur dix
  autres et x 0,95 (0,86 à 1,05) avec Hy4 Flash. Tous essais de contrôle réunis,
  128 réussites sur 142 avec elle et 133 sur 143 sans. Gain non confirmé.

## Hy4 Flash, 20 tâches standard

Agion allégé 40 / 40, Pi 38 / 39. Tokens écrits par tâche : 3,7 k et 4,1 k.

Entre parenthèses : intervalles à 95 %. Coûts aux prix publics, hors heures pleines.
