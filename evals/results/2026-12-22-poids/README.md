# Ce qui pèse dans une exécution, 22 décembre 2026

Modèle `deepseek-flash`, effort moyen, Windows 11.

## Première demande

| | Consignes | Outils | Total |
|---|---|---|---|
| Agion | 3,2 Ko | 14,0 Ko | 17,2 Ko |
| Pi | 16,5 Ko | 2,8 Ko | 19,3 Ko |

Les consignes de Pi comprennent ici la liste des compétences installées sur
l'ordinateur. Avec les outils à la demande, la première demande d'Agion n'est donc
plus la cause de l'écart. Sur les 20 tâches standard, il vient de la réflexion du
modèle (2,7 fois plus de texte), des résultats d'outils (2 fois) et des arguments
(1,9 fois).

## Résultats d'outils allégés

674 résultats enregistrés, passés dans `tools/lean.rs` : environ 24 % de caractères
en moins. C'est un calcul sur d'anciens passages ; l'effet réel est mesuré dans
[`2026-12-22-commandcode`](../2026-12-22-commandcode/README.md).

## Quatre réglages, sur six tâches

Trois passages prévus par tâche. Cinq des 72 ont été coupés par le service, faute de
solde, et sont exclus. Moyenne par tâche, sur les passages complets :

| Variante | Passages | Étapes | Tokens lus | Tokens écrits |
|---|---|---|---|---|
| Actuel | 17 | 6,3 | 66,7 k | 8,0 k |
| Sans température ni top_p | 16 | 5,9 | 53,8 k | 6,7 k |
| Réponse limitée à 32 000 tokens | 17 | 6,7 | 73,5 k | 7,9 k |
| Consignes courtes | 17 | 6,3 | 59,2 k | 7,0 k |

Pas de conclusion : sur une même tâche et une même variante, les tokens écrits
varient jusqu'à cinq fois d'un passage à l'autre. Aucun de ces réglages n'a été
changé.
