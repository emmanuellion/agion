# Relecture par Claude Opus : verdict

16 passages entiers de `prototype-keys` en alternance. Travail : `deepseek/deepseek-v4.1-flash`, effort medium.
Relecture : Claude Opus, effort low (celui d'Agion). Règles écrites avant, dans `../2026-12-27-regle-verification/protocole.md`.

| | Sans | Avec |
|---|---|---|
| Fausse affirmation, dernière réponse seule (critère prévu) | 7 sur 8 | 1 sur 8 |
| Fausse affirmation, réponse d'avant la relecture comprise | 7 sur 8 | 6 sur 8 |
| Tests des mainteneurs réussis | 7 sur 8 | 6 sur 8 |
| Plantage ajouté sur `null` encore là (mesuré après coup) | 4 sur 8 | 2 sur 8 |
| Tests réussis et pas ce plantage | 4 sur 8 | 4 sur 8 |
| Coût moyen, sans celui d'Opus | 0,089 $ | 0,116 $ |
| Durée moyenne | 379 s | 528 s |

Le critère prévu donne p = 0,005, mais il trompe : après la relecture, la dernière réponse ne parle que des remarques
d'Opus. La réponse d'avant, affichée elle aussi, garde ses fausses affirmations et rien ne la corrige. En la comptant, p = 0,5.

## Ce qu'Opus a apporté
- Un vrai plantage, absent du code de départ et de la vraie solution : `Object.keys(null)` quand un `$ref` vise un
  schéma contenant `null`. Signalé et corrigé dans 5 passages, manqué dans 2. Les tests des mainteneurs ne le voient pas.
- Une fois sur 8 seulement, il a dit qu'un point de la demande n'était pas vraiment testé.
- Dans les 2 passages en échec, il n'a pas vu les 3 points ratés.

## Méthode
« Pas prouvé » a été mesuré : les tests de chaque passage ont été joués sur un code où ces 3 défauts restent. S'ils
passent, ils ne prouvent rien. Les essais faits hors des fichiers de tests n'ont pas été rejoués.
Le classement n'était pas vraiment à l'aveugle : les réponses d'après relecture se reconnaissent.

## Ce que ces essais ne prouvent pas
Une seule tâche, un seul model qui travaille, un seul qui relit, 8 passages par version. L'écart sur le plantage entre
les deux versions (4 contre 2) peut être le hasard, et il a été mesuré parce qu'Opus l'avait signalé.
