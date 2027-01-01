# Terminal-Bench 2.1, 31 décembre 2026

Agion 0.4.1, DeepSeek V4.1 Flash en effort élevé par CommandCode, 87 tâches, 3 essais par tâche :
**210 réussites sur 261, soit 80,5 %**. Un essai par ligne dans `essais.csv`. Pour le refaire :
[`evals/README.md`](../../README.md), « Terminal-Bench 2.1 ».

| Agent | Essais réussis | Réussite |
|---|---:|---:|
| Prime Agent | 216 / 261 | 82,8 % |
| Oppi | 214 / 261 | 82,0 % |
| **Agion** | **210 / 261** | **80,5 %** |
| Claude Code | 202 / 261 | 77,4 % |
| Codex | 199 / 261 | 76,2 % |
| DeepSeek Harness | 193 / 261 | 73,9 % |
| Pi | 191 / 261 | 73,2 % |
| Oh My Pi | 178 / 261 | 68,2 % |

## Ce qui est comparable, et ce qui ne l'est pas

- Les scores des autres viennent du [classement public](https://huggingface.co/spaces/harness-hub/harness-leaderboard), version 0.1.25 : même modèle, même
  effort, mêmes tâches, 261 essais par agent. Agion serait 3e ex æquo avec Freehand 013, sur 30.
- Ils tournaient sur plusieurs services, DeepInfra pour 62 % des essais, Agion sur CommandCode. Le passage d'Agion n'a pas été soumis.
- Le classement compte comme échec une réussite où l'agent a eu accès à la réponse. Les outils web
  d'Agion étaient coupés, mais ses commandes avaient le réseau. Les adresses de ses 210 réussites ont
  donc été relevées par un script : aucune ne mène aux solutions du banc. C'est notre contrôle, pas
  celui du classement.
- Sans ce contrôle, sur les seuls tests, Agion serait 11e ex æquo sur 30 : Claude Code aurait 207
  réussites et DeepSeek Harness 218.
- Avec 261 essais, l'écart avec Claude Code et Codex peut tenir au hasard. Il est net avec Oh My Pi.

## Les 51 échecs

28 réponses fausses, 13 fois le temps écoulé, 7 arrêts par la garde contre les boucles, 3 fois la
limite de 200 étapes. Les deux derniers ont été corrigés après ce passage, sans nouvelle mesure.
