<div align="center">

<img src="public/icon.png" width="112" alt="Logo d'Agion" />

# Agion

**L'agent IA de bureau qui montre ses preuves, avec le modèle de ton choix : sur ton ordinateur, par API ou avec Claude Code, Codex et d'autres agents.**

[![Version](https://img.shields.io/badge/version-0.11.0-orange)](https://github.com/emmanuellion/agion/releases/latest)
[![Plateformes](https://img.shields.io/badge/plateformes-Windows%20%7C%20macOS-lightgrey)](#téléchargement)
[![Tauri](https://img.shields.io/badge/Tauri-2-24C8DB)](https://tauri.app)
[![Licence MIT](https://img.shields.io/badge/licence-MIT-blue)](LICENSE)

**[Télécharger](https://github.com/emmanuellion/agion/releases/latest)** ·
[Fonctionnalités](#fonctionnalités) ·
[Mesures](#mesures) ·
[Construire](#construire-depuis-les-sources) ·
[Architecture](docs/ARCHITECTURE.md) ·
[Sécurité](SECURITY.md) ·
[English](README.en.md)

<br />

![Une conversation à gauche, la page que l'agent construit à droite](docs/screenshots/apercu.webp)

</div>

Agion lit et modifie tes fichiers, lance des commandes, cherche sur le web, crée des
documents Office et confie du travail à d'autres agents. Tu vois ce qu'il fait, tu
valides ce qui compte et tu peux annuler ses modifications de fichiers.

Un agent écrit facilement « les tests passent » sans les avoir lancés. Sous chaque réponse qui
affirme une vérification, Agion met donc la commande qui le montre, ou dit qu'il n'y en a pas.

Pas de compte Agion, pas de télémétrie. Conversations, réglages et historique restent
sur ton ordinateur, et tu peux garder tes conversations sur [ton propre serveur](#tes-conversations-sur-tous-tes-ordinateurs)
pour les retrouver ailleurs. Avec un modèle local, tes messages aussi ; avec un modèle en ligne,
ils partent chez le provider que tu as choisi.

| Accueil | Réglages |
|---|---|
| ![Écran d'accueil avec les dernières conversations](docs/screenshots/accueil.webp) | ![Réglages d'apparence et leurs huit palettes](docs/screenshots/reglages.webp) |

![Trois subagents au travail et une demande d'autorisation](docs/screenshots/subagents.webp)

## Mesures

[Terminal-Bench 2.1](https://github.com/harbor-framework/terminal-bench-2-1) : 87 tâches de terminal,
3 essais chacune, jugées par les tests du banc. Le même modèle pour tous, DeepSeek V4.1 Flash en
effort élevé.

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

Les autres scores viennent du [classement public](https://huggingface.co/spaces/harness-hub/harness-leaderboard), qui compare 29 agents : Agion s'y placerait
3e ex æquo. Son passage a été fait par son auteur, avec la version 0.4.1 et un autre service pour le
modèle, et n'a pas été soumis au classement. Quelques points d'écart, comme avec Claude Code, peuvent
tenir au hasard. Le classement écarte les réussites où l'agent a eu accès à la réponse ; pour Agion, ce
contrôle est le nôtre, et sans lui il serait 11e. [Méthode et résultats](evals/results/2026-12-31-terminal-bench).

## Téléchargement

| Système | Fichier |
|---|---|
| Windows 10 / 11 (x64) | `Agion_<version>_x64-setup.exe` |
| macOS 14+ (Apple Silicon) | `Agion_<version>_aarch64.dmg` |

Les fichiers publiés sont dans les [releases](https://github.com/emmanuellion/agion/releases/latest).

- **Windows** : lance le `.exe`. Si SmartScreen s'affiche, choisis **Informations
  complémentaires → Exécuter quand même**.
- **macOS** : glisse Agion dans Applications, puis **clic droit → Ouvrir** la première
  fois. Depuis macOS 15 : ouvre-le une fois, puis **Réglages Système → Confidentialité et
  sécurité → Ouvrir quand même**. Une app construite sur ton Mac s'ouvre directement.

### Premier lancement

1. Choisis un model :
   - **Claude Code, Codex, Command Code, Gemini CLI, OpenCode ou Cursor** : s'il est installé et
     connecté, Agion propose de l'utiliser ;
   - **en ligne** : colle la clé d'un provider, Agion la vérifie ;
   - **local** : Agion télécharge Qwen3.5 (2,6 ou 5,3 Go selon ta mémoire), ou prend un fichier
     `.gguf` : celui trouvé dans `~/Models`, ou celui que tu choisis. Sur Windows et Linux, il
     cherche aussi dans Téléchargements, Bureau et Documents.
2. Ouvre un dossier, ou discute sans dossier.
3. Demande : « Trouve pourquoi les tests échouent et corrige », « Fais un tableau Excel
   de ces dépenses », « Compare ces trois PDF ».

## Fonctionnalités

### Réponses prouvées

Actif de base, et discret : une ligne apparaît sous la réponse quand la preuve manque, rien quand
elle est là. Ça se coupe dans Réglages, « Réponses et limites ».

- **Chaque « testé » ou « vérifié » est comparé à ce qui a tourné** : la commande a réussi et rien
  n'a changé depuis, elle a échoué, elle date d'avant la dernière modification, ou elle n'existe pas.
- **Avec tous les models** : local, par API, Claude Code, Codex et les autres agents. Agion lit
  son propre journal, sans demander à un model.
- **Renvoyé à l'agent** : si la preuve manque, il est prié une fois de vérifier ou de corriger sa
  phrase avant de te répondre.
- **Une preuve dit ce qui a tourné, pas que la réponse est vraie** : un test peut réussir et ne
  pas couvrir le point affirmé.

### Models

- **En local** avec llama.cpp, **par API** compatible OpenAI ou au format Messages
  d'Anthropic (OpenRouter, DeepSeek, OpenAI, Anthropic, Mistral, Ollama, LM Studio…), ou
  avec **Claude Code**, **Codex** (ChatGPT), **Command Code**, **Gemini CLI**, **OpenCode** ou
  **Cursor**, et l'abonnement que tu y as.
- **Reprendre une session** de Claude Code, Codex, OpenCode ou Command Code commencée dans le
  terminal, avec le même model ou un autre : l'original ne change pas.
- **Model, effort et validation par conversation**, sous la zone de saisie. Les efforts
  proposés suivent le model choisi.
- **Changer de model en route** : « Compact » résume la conversation, puis la continue
  avec un autre model. Un réglage la raccourcit sans résumé, donc sans token.
- **Reprise automatique** après une limite d'utilisation, et model de secours au choix.
- **Tokens, cache, coût et crédit** visibles, subagents compris, avec un bilan par jour, par projet
  et par model.
- **Alertes et arrêts** en argent, en tokens ou en minutes, pour une conversation, une journée,
  un subagent, un objectif ou une tâche planifiée.
- **Comparer des models** : la même demande à 2, 3 ou 4 models, leurs réponses et leurs changements
  côte à côte, et tu gardes ceux que tu préfères.

### Travail sur les fichiers et le code

- **Fichiers** : lire, écrire, modifier, déplacer, chercher par nom, par texte ou par
  pertinence.
- **Annulation** : chaque modification est listée et s'annule seule. Tu peux aussi
  revenir à un message précédent.
- **Panneau de code** : arborescence, coloration syntaxique, modifications en direct et
  notes ligne par ligne à envoyer à l'agent.
- **Aperçu en direct** de la page ou du site que l'agent construit.
- **Terminal** intégré, ouvert dans le dossier de la conversation, avec la sortie des sites lancés par l'agent.
- **Serveurs de langage** : erreurs, définitions, usages et renommage avec
  rust-analyzer, typescript-language-server, pyright, gopls et clangd.
- **Git** : une conversation peut travailler dans sa propre copie du dépôt, sur sa branche.
- **Pull requests** : les lire, les annoter et en ouvrir avec [GitHub CLI](https://cli.github.com).

### Documents, données et web

- **Word, Excel, PowerPoint** : création, modification et contrôle avec aperçu.
- **PDF et images** : lecture du texte, même scanné ; les models qui le permettent voient
  aussi l'image.
- **CSV et SQLite** : requêtes SQL et graphiques.
- **Python 3.12 inclus**, avec les bibliothèques de documents. Rien à installer.
- **Web** : recherche DuckDuckGo, Brave, Tavily ou SearXNG, lecture de pages,
  téléchargements, appels HTTP et vrai navigateur où l'agent clique et remplit.
- **Images, sons et vidéos** affichés ou joués dans la conversation.
- **Schémas Mermaid et formules mathématiques** dessinés dans les réponses.

### Des conversations qui se coordonnent

Ouvre plusieurs conversations sur le même projet : elles évitent d'écraser le travail des autres.

- **Chacune voit les autres** : leur demande, leur dernière action et les fichiers qu'elles ont changés.
- **Elles s'écrivent** pour se répartir les fichiers, annoncer un changement ou poser une question.
- **Agion prévient** celle qui change un fichier qu'une autre a changé. Elle sait que ce travail
  n'est pas le sien : elle ne l'annule pas et ne le met pas dans ses commits.
- **Tu suis l'échange** dans la conversation : une ligne par message, avec les fichiers en commun.
- **Avec tous les models**, Claude Code et Codex compris.

Pour les séparer tout à fait, une conversation peut aussi travailler dans sa propre copie Git.

### Subagents et travail en autonomie

- **Subagents** en parallèle ou en arrière-plan, suivis en direct. Tu choisis les models
  permis et peux créer les tiens, avec leur rôle et leurs consignes.
- **Mode plan** en lecture seule, et plan d'étapes suivi pendant le travail.
- **`/goal`** garde l'agent au travail jusqu'à ce que l'objectif soit atteint.
- **Tâches planifiées** à heure fixe, à intervalle, ou quand un fichier est déposé, une pull
  request ouverte ou la CI en échec, dans le projet de ton choix.
- **Relecteur** optionnel, qui vérifie le travail avant la fin.
- **Questions à choix** quand une décision t'appartient.

### Tes conversations sur tous tes ordinateurs

Commence sur un ordinateur, continue sur un autre. Tes conversations, leurs pièces jointes et leurs
images sont gardées sur ton propre serveur. L'agent, lui, travaille toujours sur ton ordinateur.

1. Sur un serveur Debian ou Ubuntu, colle cette ligne :

   ```bash
   curl -fsSL https://raw.githubusercontent.com/emmanuellion/agion/main/scripts/vps/installer.sh | sudo bash
   ```

2. Le script demande la clé de ton ordinateur : copie-la dans Agion, **Réglages, Serveur**. Cette page
   donne aussi la même ligne avec la clé déjà dedans.
3. Recopie dans Agion l'adresse et le port affichés à la fin, teste la connexion, puis active la
   synchronisation. Pour un autre ordinateur, relance la ligne avec sa clé.

- **Un seul écrit à la fois** dans une conversation. Si deux ordinateurs ont écrit hors ligne, les
  deux versions sont gardées.
- **Hors ligne, Agion marche normalement** et envoie plus tard.
- **Une conversation supprimée** reste 30 jours dans la corbeille du serveur.
- **Un accès limité à ce dossier** : pas de terminal, pas de mot de passe, une clé par ordinateur.
  Les conversations ne sont pas chiffrées sur le serveur : choisis-en un à toi.

Ce que le script change, et comment le retirer : [scripts/vps](scripts/vps/README.md).

### Extensions

- **Skills** : des consignes réutilisables, appelées avec `/`. Ceux de Claude Code, Codex et des autres agents de l'ordinateur s'importent dans les réglages.
- **Plugins** au format [Agent Plugins](https://agent-plugins.org), Claude Code ou Codex,
  installés depuis GitHub, un dépôt Git ou le disque.
- **MCP** : GitHub, Gmail, Google Drive et Google Agenda prêts à connecter, ou tout
  serveur local (stdio) ou en ligne (HTTP, jeton, OAuth). L'agent peut les ajouter
  lui-même, Blender par exemple.
- **Hooks** : tes commandes lancées avant une action, après une modification ou à la fin.
- **Mémoire** entre les conversations, et consignes de projet lues dans `AGION.md`,
  `AGENTS.md` ou `CLAUDE.md`.

### Au quotidien

- **Plusieurs conversations à la fois**, côte à côte si tu veux. Un fichier glissé et tenu sur l'une d'elles, dans
  la barre latérale, l'ouvre.
- **Écrire pendant que l'agent travaille** : il lit ton message à l'étape suivante.
- **Projets** avec leur dossier et leurs consignes ; épingler, dupliquer, exporter,
  sélectionner plusieurs conversations.
- **`@`** cite un fichier ou une autre conversation, **`/`** ouvre les commandes et les skills.
- **Recherche par le sens** dans les conversations, avec un petit model de 115 Mo qui tourne sur
  l'ordinateur (à télécharger dans les réglages).
- **Lecture à voix haute** des réponses, avec les voix de l'ordinateur.
- **Dictée vocale** avec Whisper, le texte apparaît pendant que tu parles et ta voix reste sur
  l'ordinateur. Sur Mac, le model (547 Mo) se télécharge dans les réglages, onglet « Voix ».
- **Contrôle de l'ordinateur** : l'agent voit l'écran, clique et tape (Windows, désactivé
  par défaut).
- **En français ou en anglais**, au choix dans Réglages, Général.
- **Apparence** : clair, sombre ou système, huit palettes, couleur principale au choix et
  scène de saison en 3D à l'accueil.
- **Stockage** : ce qu'Agion garde sur l'ordinateur, à supprimer ou vider depuis les réglages.
- **Mises à jour** vérifiées en arrière-plan, installées quand tu cliques.

### Raccourcis et commandes

Sur Mac, `Ctrl` devient `⌘`, sauf pour `Ctrl+Tab`.

| Raccourci | Action | Commande | Action |
|---|---|---|---|
| `Ctrl+K` | Palette de commandes | `/goal` | Donner un objectif |
| `Ctrl+N` | Nouvelle conversation | `/compact` | Résumer la conversation |
| `Ctrl+J` | Terminal | `/model`, `/effort` | Changer de model ou d'effort |
| `Ctrl+B` | Liste des conversations | `/usage` | Voir les tokens, le coût et le quota |
| `Ctrl+,` | Réglages | `/help` | Voir les commandes |
| `Ctrl+Tab` | Conversation suivante (`Maj` : précédente) | `/compare` | Comparer des models |

## Tools de l'agent

Chacun se désactive dans **Réglages, Tools et web**. Ils sont déclarés dans
[`catalog.rs`](src-tauri/src/tools/catalog.rs).

| Domaine | Tools |
|---|---|
| Fichiers | `list_dir` `read_file` `write_file` `edit_file` `apply_patch` `make_dir` `move_path` `delete_path` `open_path` `undo_last` |
| Recherche et code | `find_files` `search_text` `outline` `diagnostics` `code_navigation` |
| Commandes | `run_command` `command_status` `run_python` `speed_up` `python_setup` |
| Web | `web_search` `fetch_url` `http_request` `download_file` `browse` `browser_session` |
| Documents et données | `read_document` `office_create` `office_edit` `inspect_artifact` `query_data` `read_image_text` `view_image` |
| Ordinateur | `clipboard` `screenshot` `computer` |
| Organisation | `update_plan` `ask_user` `delegate` `compact` `other_sessions` `tell_session` `remember` `recall` `forget` |
| Extensions | `load_skill` `mcp_manage` `use_tool` `mcp__<serveur>__<outil>` |

## Sécurité

- **Trois modes de validation** : tout valider, valider les modifications ou sans validation.
  Par défaut, lire et chercher ne demandent rien, les tests du projet partent seuls quand la
  sandbox les retient, et chaque demande dit pourquoi elle est là. Lire un fichier de clés
  demande aussi, et une suppression demande à chaque fois.
- **Portée** : l'agent part du dossier choisi et peut atteindre le reste de l'ordinateur.
  Le **Mode restreint** confine ses tools de fichiers au dossier.
- **Sandbox** pour Python, le shell et les hooks : Seatbelt sur macOS, AppContainer sur
  Windows (à activer). Écritures limitées, réseau bloqué. Sur macOS, Claude Code et Codex
  peuvent garder leurs commandes dans la leur (à activer).
- **Clés et jetons chiffrés** dans les réglages, sur macOS et Windows.
- **Web** : les adresses locales et privées sont refusées, sauf un serveur que l'agent a
  lancé lui-même. Une liste de domaines permis est possible.
- **Journaux locaux** : `audit.jsonl` pour les actions, `calls/` pour les appels au model,
  sans les messages ni les clés.

À savoir avant de t'en servir :

- Les serveurs MCP et les sites lancés par l'agent tournent avec tes droits, hors sandbox.
- La sandbox limite l'écriture et le réseau, pas la lecture.
- En mode « Sans validation », et pour une tâche planifiée réglée ainsi, l'agent agit seul.

Détails : [SECURITY.md](SECURITY.md).

## Construire depuis les sources

Il faut Node.js 22.22.2+ ou 24.15+, Rust stable ≥ 1.92, CMake 3.20+ et Git, avec en plus :

- **macOS** : `xcode-select --install`
- **Windows** : Visual Studio 2022 ou ses Build Tools, avec C++

### macOS

```bash
git clone https://github.com/emmanuellion/agion && cd agion
npm ci
npm run app:build
```

La première fois, le script récupère et compile `llama-server` et le moteur de la
dictée, puis prépare Python. Le `.dmg` arrive dans `src-tauri/target/release/bundle/dmg/`.

```bash
npm run app:install             # met la version compilée dans Applications
npm run app:uninstall           # la retire et garde tes données
npm run app:uninstall -- --tout # retire aussi conversations, réglages et models
```

Tout ce qui est retiré va à la Corbeille. Dans l'app, la désinstallation est dans « Réglages →
Stockage ».

### Windows

```powershell
git clone https://github.com/OVHai-LLM/llama.cpp llama.cpp-olala
git clone https://github.com/emmanuellion/agion; cd agion
npm ci
.\scripts\build-llama.ps1 -LlamaRepo ..\llama.cpp-olala   # une seule fois
npm run app:build
```

Les installateurs arrivent dans `src-tauri\target\release\bundle\nsis\` et `msi\`.

### Développer et tester

`llama-server` doit avoir été compilé une fois : `./scripts/build-llama.sh` sur Mac, la
commande ci-dessus sur Windows. Sur Mac, il faut aussi le moteur de la dictée :
`./scripts/build-whisper.sh`.

```bash
npm run prepare:python   # une seule fois
npm run app:dev          # l'app, rechargée à chaque modification
npm test                 # tests de l'interface
npm run test:rust        # tests du moteur, sandbox compris
npm run build            # types et build de l'interface
```

## Architecture

```text
Interface React ── Tauri 2 ── boucle d'agent (Rust)
                                 ├── models : llama-server · API · Claude Code et autres agents
                                 ├── tools  : fichiers · code · web · Office · MCP
                                 └── données locales : réglages, conversations, journaux
```

```text
src/components/        interface : chat, layout, settings, overlays, ui
src/hooks/  src/lib/   état de l'app et fonctions partagées
src-tauri/src/agent/   boucle d'agent, subagents, Claude Code et autres agents
src-tauri/src/tools/   catalogue des tools et leur code
src-tauri/src/         models, conversations, MCP, plugins, serveur local
scripts/  release/     build et packaging
evals/                 essais de l'agent sur de vraies tâches
```

Pour aller plus loin : [Architecture](docs/ARCHITECTURE.md) ·
[Python et Office](docs/PYTHON.md) · [Serveur](docs/SERVEUR.md) · [Windows](docs/WINDOWS.md) ·
[Changelog](CHANGELOG.md)

## Périmètre

Agion est tenu par une seule personne. Pour que le reste soit solide, deux parties sont gelées :
elles restent dans l'app et leurs bugs se corrigent, mais elles ne gagnent plus de fonctions.

- Le **contrôle de l'ordinateur** (souris et clavier).
- L'ajout de **nouveaux agents** : Claude Code, Codex, Command Code, Gemini CLI, OpenCode et
  Cursor restent pris en charge.

Le travail va d'abord à trois choses : des réponses prouvées qui voient plus de cas, des
validations qui demandent au bon moment, et des installateurs signés.

## Limites connues

- Les réponses prouvées reconnaissent les phrases courantes, en français et en anglais, pas toutes.
  Un fichier changé par une commande lancée hors d'Agion leur échappe.
- En anglais, le menu de la barre des menus et le journal restent en français.
- Les installateurs n'ont pas de certificat d'éditeur, d'où les avertissements au premier
  lancement.
- La sandbox Windows est désactivée par défaut ; `dir` et `cd` y échouent
  ([détails](docs/WINDOWS.md)).
- Le contrôle de l'ordinateur ne voit que l'écran principal et ignore les programmes
  lancés en administrateur.
- Une copie git part du dernier commit, sans les fichiers ignorés, et ne marche pas avec
  la sandbox.
- Les tâches planifiées ne partent que si Agion tourne. Une tâche manquée est lancée une
  fois au retour. Pour qu'elles partent toujours, [installe Agion sur un serveur](docs/SERVEUR.md).
- Les tâches lancées par une pull request ou par la CI demandent [GitHub CLI](https://cli.github.com)
  connecté, et regardent GitHub toutes les 2 minutes.
- Codex et Gemini CLI lancent sans demander les commandes qu'ils jugent sans effet (`ls`, `cat`).
- Command Code, Gemini CLI, OpenCode et Cursor lisent les messages envoyés pendant leur travail à la
  fin de leur réponse, pas au milieu. Le quota ne s'affiche que pour Claude Code et Codex.
- Les limites d'argent suivent les prix donnés dans Models : l'abonnement d'un agent, le model
  local ou un model sans prix se limitent en tokens. L'arrêt se fait entre deux étapes, le total peut
  donc dépasser un peu.
- Les erreurs et la navigation dans le code demandent le serveur de langage installé.
- La recherche par pertinence dans les fichiers compare les mots, pas le sens (BM25).
- Les aperçus Office demandent LibreOffice, QuickLook, Chrome ou Edge.
- Le mode à grammaire GBNF, optionnel, n'a pas été validé avec le model Olala réel.

## Licence

[MIT](LICENSE). Les composants tiers et les poids Olala gardent leurs licences :
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
