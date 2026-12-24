<div align="center">

<img src="public/icon.png" width="96" alt="Agion" />

# Agion

**Un agent IA local, privé et réellement outillé.**

macOS · Windows · Olala 7A1B · llama.cpp · Tauri 2

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows-lightgrey)]()
[![Tauri](https://img.shields.io/badge/Tauri-2.x-24C8DB)](https://tauri.app)
[![Version](https://img.shields.io/badge/version-0.1.0-orange)](https://github.com/emmanuellion/agion/releases)

**[Télécharger la dernière version](https://github.com/emmanuellion/agion/releases/latest)** · [Documentation](docs/ARCHITECTURE.md) · [Sécurité](SECURITY.md)

</div>

---

Agion est une application de bureau qui fait tourner un modèle Olala en local avec
llama.cpp, puis lui donne des outils pour travailler sur votre ordinateur :
fichiers, recherche web, Python, documents Office et aperçus de livrables.

Pas de cloud par défaut, pas de télémétrie, pas de compte. Le modèle, les outils,
les approbations et l'historique restent sur la machine.

## Aperçu

| Sombre | Clair |
|---|---|
| ![Chat sombre](docs/screenshots/chat-dark.png) | ![Chat clair](docs/screenshots/chat-light.png) |

Avant d'écrire, de supprimer ou de lancer une commande, l'agent montre ce qu'il
va faire et attend un accord :

![Demande d'autorisation](docs/screenshots/approval-dark.png)

Chaque outil se coupe individuellement dans les réglages avancés :

![Liste des outils](docs/screenshots/tools-light.png)

## Fonctionnalités

- **Agent local ou API** — Olala via llama.cpp en local, ou n'importe quelle API
  compatible OpenAI (URL, modèle, clé) configurée dans l'app.
- **Outils fichiers** — lire, écrire, modifier, déplacer, supprimer, lister et
  rechercher, à partir de l'espace de travail, avec sauvegarde et **undo**.
- **Recherche web** — DuckDuckGo, Brave, Tavily ou SearXNG, avec lecture des pages.
- **Python 3.12 embarqué** — runtime autonome inclus dans l'app, avec
  `python-docx`, `openpyxl`, `python-pptx`, `Pillow`, `PyMuPDF` et `mammoth`.
  Aucune installation Python séparée.
- **Word, Excel, PowerPoint** — création et modification de vrais fichiers
  `.docx`, `.xlsx` et `.pptx` via Python.
- **Contrôles sans vision** — `inspect_artifact` vérifie la structure, les
  formules, les liens, les images et les pages, puis génère des aperçus PNG.
- **Recherche projet BM25** — `search_text` avec `by_meaning` retrouve le
  contexte utile dans le code et les documents, avec chemin et ligne. Les
  identifiants comptent aussi par morceaux (`calculate_total` répond à
  « calculate total »).
- **Navigateur headless** — `browse` capture une page ou retourne son DOM rendu.
- **LSP réel** — `diagnostics` avec un fichier interroge rust-analyzer,
  typescript-language-server, pyright, gopls ou clangd via JSON-RPC stdio.
- **Diagnostics** — `diagnostics` interroge le serveur de langage sur un fichier
  ou lance la vérification du projet.
- **Office structuré** — `office_create` crée des documents Word, classeurs
  Excel et présentations PowerPoint depuis une structure JSON.
- **Mode plan** — l'agent propose un plan en lecture seule, sans modification.
- **Skills** — compétences réutilisables (rédaction, revue de code, analyse,
  recherche, pédagogie), activables et éditables depuis les réglages. Dans la
  zone de saisie, `/` ouvre la liste des compétences activées : `/blender fais
  un cube` charge la compétence et l'applique à la demande.
- **Plugins** — compétences et serveurs MCP réunis dans un dossier, installés
  depuis GitHub, un dépôt Git ou le disque : format ouvert
  [Agent Plugins](https://agent-plugins.org), plugins Claude Code et Codex. Un
  compteur de tokens et un minuteur du cache sont livrés avec Agion et se
  désactivent au même endroit.
- **Côte à côte** — glisse une conversation de la barre latérale sur la fenêtre pour
  l'ouvrir à côté des autres, à deux ou plus. Chacune garde son agent, sa zone de saisie et son dossier.
- **Dictée vocale** — le bouton micro de la zone de saisie enregistre ta voix et
  l'écrit, avec Whisper large-v3 gardé en mémoire : les mots apparaissent pendant que
  tu parles, Entrée arrête et insère le texte, Échap annule. La langue et l'état du
  moteur sont dans **Réglages, Dictée vocale**.
- **Écran d'accueil** — une scène de saison en 3D sur la conversation vide : flocons,
  pétales, lucioles ou feuilles selon le mois. La souris déplace la caméra et repousse
  les particules, un clic envoie une rafale.
- **Réglages avancés** — les paramètres techniques sont masqués par défaut.
- **Providers** — un seul compte (OpenRouter, CommandCode…) donne accès à
  des modèles de plusieurs éditeurs, Claude compris : ils arrivent tous dans le
  sélecteur, et tu dis lesquels les sous-agents peuvent utiliser.
- **Claude Code** — s'il est installé et connecté sur l'ordinateur, Agion propose de
  lui confier les conversations, avec ton compte et tes validations. Ses sous-agents
  passent par Agion, sur les seuls modèles que tu autorises
- **Consommation et crédit** — chaque connexion API affiche ses tokens
  consommés et le crédit restant, lu chez le service (DeepSeek, OpenRouter) ou
  estimé depuis un montant que vous saisissez. En bas de la barre latérale, la
  journée en cours : ce qu'elle a coûté et ses tokens, ou ses tokens seuls sans prix.
- **Plusieurs conversations à la fois** — jusqu'à quatre conversations
  génèrent en même temps avec une API ; en local, autant que le réglage
  « Requêtes en parallèle ».
- **Écrire pendant que l'agent travaille** — le message est lu à l'étape
  suivante, sans attendre la fin de la réponse.
- **Historique des modifications** — chaque écriture, déplacement ou
  suppression de l'agent est listé et s'annule séparément.
- **Tâches planifiées** — une demande lancée seule dans une nouvelle
  conversation, à heure fixe ou à intervalle, tant qu'Agion tourne. Une
  tâche peut démarrer dans un projet, avec son dossier et ses consignes.
  Agion peut se lancer avec la session et rester actif fenêtre fermée.
- **Prompts et ressources MCP** — depuis le menu « MCP » de la zone de
  saisie, un prompt d'un serveur s'ajoute au message et une ressource s'y
  joint comme un fichier ; l'agent liste et lit aussi les ressources seul.
- **Conversations épinglées, coût et crédit** — une conversation se garde en
  tête de liste, affiche ce qu'elle a coûté, et le crédit restant de la
  connexion reste visible dans la barre latérale, avec une alerte sous un
  seuil.
- **Recherche dans les réglages** — un réglage se trouve par son nom ou un mot
  voisin.
- **Modèle, réflexion et validation sous la zone de saisie** — on change de
  modèle, d'effort de raisonnement ou de mode d'approbation sans ouvrir les
  réglages.
- **Plan de tâche** — l'agent tient une liste d'étapes (`update_plan`) affichée
  pendant le travail.
- **Sous-agents** — `delegate` confie une mission à un second agent, pour garder
  le contexte principal court (à partir de 32 000 tokens). Il est en lecture
  seule, sauf avec `write` : ses modifications demandent alors ton accord. Le
  modèle principal choisit le modèle et l'effort de chaque sous-agent parmi tes
  connexions. Réglages, Subagents permet d'exclure ceux dont tu ne veux pas. Sur un
  modèle en ligne, ceux qui ne font que lire travaillent en même temps, et la
  conversation montre en direct ce que fait chacun. Certains travaillent en
  arrière-plan pendant que l'agent continue, et tu peux créer les tiens, avec leur rôle.
- **Objectif** — `/goal` garde l'agent au travail jusqu'à ce que l'objectif soit atteint.
- **Fichiers dans le message** — `@` cherche un fichier du dossier et le joint.
- **Copie git** — une conversation travaille dans sa propre copie du dépôt (worktree) et
  sur sa branche.
- **Pull requests** — les lire, les annoter ligne par ligne, en ouvrir une, avec
  [GitHub CLI](https://cli.github.com).
- **Dupliquer** — une conversation entière, ou depuis un message.
- **Téléphone** — suivre l'agent et valider ses actions depuis le même réseau, après
  avoir scanné un QR code (désactivé par défaut).
- **Questions** — quand un choix t'appartient, l'agent te propose des réponses à
  cliquer (`ask_user`) au lieu de deviner.
- **Documents** — `read_document` lit les PDF et fichiers Office,
  `download_file` enregistre un fichier public dans l'espace de travail.
- **Refaire une réponse** — relance le dernier message sans le retaper.
- **Palette de commandes** — `⌘K` / `Ctrl+K` pour les actions rapides.
- **Résultat de chaque demande** — sous la réponse : images, fichiers touchés et
  « Annuler ces modifications ». Les fichiers écrits par une commande ou un script
  n'y sont pas listés.
- **Aperçu en direct** — la page HTML que l'agent écrit, ou le site qu'il lance, à
  côté de la conversation, mise à jour à chaque modification. Un site lancé dans le
  bac à sable Windows n'est pas joignable : une page HTML simple, si.
- **Fichiers et code** — l'arborescence du dossier et, à côté, le fichier ouvert avec sa
  coloration syntaxique. Les modifications de l'agent s'y affichent en direct.
- **Terminal** — `⌘J` / `Ctrl+J` ouvre ton terminal dans le dossier de la conversation.
- **Accueil** — ce qui est en cours ou attend ton accord, et tes dernières
  conversations en vignettes.
- **Sélection multiple** — Ctrl + clic ou Maj + clic dans la liste, pour épingler,
  ranger ou supprimer plusieurs conversations d'un coup.
- **Images, sons et vidéos** — ils s'affichent ou se jouent dans la réponse de
  l'agent, et s'ouvrent dans le panneau d'un clic.
- **Discuter librement** — une conversation sans dossier de travail, pour parler, poser une
  question ou chercher sur le web. L'agent garde ses outils si tu en as besoin.
- **Reprise après une limite d'utilisation** — Agion attend l'heure annoncée et
  continue tout seul, tant que l'app reste ouverte.
- **Aperçus dans le chat** — contrôles en vert/rouge et rendu paginé, avec
  ouverture du fichier dans l'application par défaut.
- **Chemins cliquables** — les chemins de fichiers et dossiers sont soulignés ;
  un clic ouvre le Finder/Explorateur ou l'application par défaut.
- **Changer de modèle sans tout renvoyer** : « Compact » liste les modèles de
  toutes tes connexions, Claude Code compris. Celui que tu choisis résume la conversation, puis la
  continue à partir du résumé et des derniers échanges. Utile quand un service n'a
  plus de crédit.
- **Contexte maîtrisé** — comptage de tokens, compaction par résumés et
  indicateur de contexte dans l'interface.
- **Hooks** : tes commandes (formatage, tests) lancées après chaque modification de
  l'agent ou à la fin de son travail ; il lit les erreurs et corrige. Lancées avant une
  action, elles peuvent la bloquer.
- **Outils contraints** — validation JSON Schema et mode optionnel à grammaire
  GBNF avec envelope JSON pour les modèles locaux.
- **Mémoire longue durée** — fichiers Markdown locaux, plafonnés et consultables
  via `remember` / `recall` / `forget`.
- **Instructions projet** — `AGION.md`, `AGENTS.md` ou `CLAUDE.md` injecté automatiquement,
  ceux des sous-dossiers quand l'agent y travaille.
- **Sandbox OS** — macOS Seatbelt et Windows AppContainer validés pour Python
  et shell : écritures limitées, réseau bloqué.
- **Approbations** — trois modes : tout demander, sûr par défaut, tout autoriser,
  avec diff pour les éditions. « Toujours autoriser » retient une commande, un
  site ou un outil.
- **Mises à jour automatiques** — téléchargées et vérifiées en arrière-plan,
  installées quand tu cliques.
- **Apparence** — thème clair, sombre ou celui du système, quatre ambiances et la
  couleur principale de ton choix.
- **Sessions locales** — historique JSON, recherche, reprise et export.
- **Git en lecture** — status, diff et log sans commande shell.
- **Modèle auto-importé** — détection du GGUF dans Téléchargements, Bureau,
  Documents ou `~/Models`, puis lien physique dans les données de l'app.

## Téléchargement

Les installateurs sont publiés dans les
[releases GitHub](https://github.com/emmanuellion/agion/releases/latest) :

| Plateforme | Fichier |
|---|---|
| macOS 14+ Apple Silicon | `Agion_<version>_aarch64.dmg` |
| Windows 10/11 x64 | `Agion_<version>_x64-setup.exe` |

### Modèle requis

Les poids Olala ne sont **pas inclus** dans la release : ils sont volumineux
(environ 5,6 Go) et leur redistribution est soumise à des droits. Agion ne
télécharge pas ces poids à votre place.

Placez un fichier `.gguf` compatible dans l'un des dossiers scannés
(Téléchargements, Bureau, Documents, `~/Models`) ou choisissez-le dans
**Réglages, Models**. L'app l'importe et démarre le serveur.

### Installation

**macOS** : ouvrir le `.dmg`, glisser Agion dans Applications, puis
**clic droit → Ouvrir** la première fois (app signée ad-hoc). Depuis macOS 15 :
l'ouvrir une fois, puis **Réglages Système → Confidentialité et sécurité →
Ouvrir quand même**. Une app construite sur ce Mac s'ouvre directement.

**Windows** : exécuter le `.exe`. Si SmartScreen apparaît :
**Informations complémentaires → Exécuter quand même**.

## Démarrage rapide

1. Installer Agion et lancer l'app.
2. Sélectionner ou laisser détecter le modèle Olala.
3. Attendre le démarrage du serveur local.
4. Demander une tâche, par exemple :
   - « Liste les projets dans mon dossier Documents/git. »
   - « Crée un rapport Word sur le projet et vérifie sa structure. »
   - « Fais un tableau Excel des dépenses et un aperçu. »

## Outils

| Outil | Rôle |
|---|---|
| `list_dir`, `read_file`, `write_file`, `edit_file`, `apply_patch` | Explorer, lire et modifier les fichiers ; `write_file` ajoute en fin de fichier avec `append` ; `edit_file` fait plusieurs remplacements en un appel avec `edits` ; `apply_patch` applique par contexte, sans `git`, et accepte des en-têtes `@@` sans numéros |
| `make_dir`, `move_path`, `delete_path`, `undo_last` | Créer, déplacer, supprimer, annuler |
| `open_path` | Ouvrir un fichier ou un dossier avec son application par défaut (programmes refusés) |
| `find_files`, `search_text`, `outline` | Chercher par nom, par texte exact ou par pertinence (BM25, `by_meaning`) ; plan d'un fichier de code avec ses numéros de ligne |
| `browser_session` | Naviguer dans un vrai navigateur : cliquer, remplir, rester connecté |
| `http_request` | Appeler une API HTTP |
| `web_search`, `fetch_url`, `download_file`, `browse` | Chercher (avec relais d'un moteur à l'autre), lire avec les liens et la suite, télécharger, rendre une page ; `localhost` seulement pour un serveur lancé par l'agent en arrière-plan |
| `read_document` | Extraire le texte d'un PDF, DOCX, XLSX ou PPTX |
| `office_create`, `office_edit`, `inspect_artifact` | Créer ou modifier un document Office, contrôler un fichier produit |
| `query_data` | Interroger un CSV ou une base SQLite en SQL, avec graphique |
| `read_image_text` | Lire le texte d'une image ou d'un PDF scanné |
| `clipboard`, `screenshot` | Presse-papiers et capture d'écran |
| `view_image` | Montrer une image ou un aperçu au modèle (en ligne : tous, et Agion s'en passe si le service refuse l'image ; en local : avec un fichier `mmproj`) |
| `run_python`, `python_setup` | Exécuter du Python, réparer le runtime inclus |
| `code_navigation` | Définition, usages et renommage d'un symbole |
| `diagnostics` | Erreurs d'un fichier (serveur de langage) ou de tout le projet (compilation) |
| `run_command`, `command_status` | Shell, commandes en arrière-plan à suivre ou arrêter (désactivés par défaut) |
| `computer` | Voir l'écran, cliquer et taper dans les programmes (Windows, désactivé par défaut) |
| `remember`, `recall`, `forget` | Mémoire entre les conversations |
| `update_plan` | Plan de la tâche, affiché au-dessus de la zone de saisie |
| `delegate` | Sous-agent dans un contexte séparé, en lecture seule ou avec `write`, attendu ou en arrière-plan (`background`) |
| `compact` | Résumer la conversation pour la raccourcir, avec ce que le résumé doit garder en priorité |
| `mcp_manage` | Lister, ajouter, modifier, supprimer, activer ou tester un serveur MCP des réglages |
| `ask_user` | Poser une question à l'utilisateur |
| `load_skill` | Charger une compétence longue, ou celle d'un plugin et ses fichiers, quand elle sert |
| `use_tool` | Lire le mode d'emploi d'un outil peu courant, puis l'appeler |
| `mcp__<serveur>__<outil>` | Outils des serveurs MCP ajoutés dans **Réglages, Serveurs MCP** : GitHub, Gmail, Google Drive, Google Agenda prêts à connecter, ou tout serveur local (stdio) ou en ligne (HTTP, jeton ou OAuth) |
| `mcp__<serveur>__list_resources`, `mcp__<serveur>__read_resource` | Ressources d'un serveur MCP qui en propose : la liste avec leurs uri, puis le texte de l'une d'elles |

Chaque outil est déclaré une seule fois dans
[`src-tauri/src/tools/catalog.rs`](src-tauri/src/tools/catalog.rs) et se
désactive dans **Réglages, Tools**, avec les réglages avancés.

Les outils sont soumis au mode d'approbation. Python et
le shell peuvent exécuter du code arbitraire : chaque appel est affiché et
demande une validation, sauf en mode **Tout autoriser**.

## Sécurité

- **Espace de travail** : c'est le dossier de départ, et les outils fichiers
  atteignent aussi le reste de l'ordinateur. Le « Mode restreint » (Réglages,
  Autorisations) les y confine.
- **Approbations** : lectures automatiques en mode sûr, écritures, suppressions et
  shell demandés, sauf en mode tout autoriser ou pour ce que tu as choisi de
  toujours autoriser.
- **Audit local** : les appels d'outils et la cause de fin de chaque réponse sont
  journalisés dans `audit.jsonl`.
- **Journal des appels** : chaque requête au modèle laisse une ligne dans
  `calls/AAAA-MM.jsonl` (conversation, dossier, modèle, effort, tokens, durée),
  sans message ni clé. Il reste sur l'ordinateur ; un outil de suivi peut le lire.
- **Web non fiable** : les instructions trouvées dans les pages sont ignorées.
- **Sandbox OS** : sur macOS (Seatbelt), Python et shell écrivent uniquement
  dans l'espace de travail, les données de l'app et les dossiers temporaires ;
  sous Windows (AppContainer), dans l'espace de travail et un dossier
  temporaire dédié. Réseau bloqué dans les deux cas.
- **Python hors sandbox** : si le sandbox est désactivé, le code Python peut
  accéder aux fichiers de l'utilisateur ; relisez-le avant d'approuver.
- **Sauvegarde/undo** : les mutations fichiers sont sauvegardées localement et
  réversibles via l'outil `undo_last`, le panneau Fichiers ou la palette de commandes.
- **Secrets** : les clés API sont stockées dans `config.json` en clair ; utilise
  une clé dédiée. Les sorties d'audit sont expurgées.
- **Chemins cliquables** : les exécutables et scripts demandent une confirmation.
- **Egress web** : liste d'autorisation de domaines dans Réglages → Web, avec les réglages avancés.
  Les adresses locales et privées sont refusées, sauf le port d'un serveur que
  l'agent a lancé en arrière-plan hors sandbox (le sandbox Windows isole ses
  serveurs du réseau).
- **Serveurs MCP** : lancés avec les droits de l'utilisateur, hors sandbox.
  Les jetons OAuth sont gardés à part, dans `mcp-tokens.json` du dossier de
  l'app, en clair comme les clés d'API.
  Un outil MCP qui ne se déclare pas en lecture seule compte comme une écriture
  (validation demandée en mode sûr, refusé en mode plan).
- **Plugins** : installés désactivés. Leurs serveurs MCP tournent avec les droits
  de l'utilisateur ; leurs commandes sont affichées avant l'activation. Les
  valeurs saisies pour un plugin sont dans `config.json`, en clair.
- **Tâches planifiées** : lancées sans personne devant l'écran. Chaque tâche
  suit le mode de validation des réglages, ou celui choisi pour elle seule.
  En « Valider les modifications », une écriture attend votre accord cinq
  minutes, puis la tâche s'arrête et reprend quand vous la relancez ; en « Sans
  validation », la tâche agit seule.
- **Aucune télémétrie**.

Détails : [SECURITY.md](SECURITY.md).

## Architecture

```text
React + Tauri 2
      │
      ├── commandes Tauri (config, sessions, serveur, outils)
      │
      ├── boucle d'agent ──► llama-server (Olala, llama.cpp)
      │        │
      │        └── outils : fichiers · web · Python · inspect_artifact
      │
      └── données locales : config, sessions, audit, aperçus, runtime Python
```

Le serveur llama.cpp est lancé en local et protégé par une clé API éphémère.
Le modèle est quantifié en q5_k_m pour rester utilisable sur 8 Go de RAM, avec
un mode faible RAM automatique.

Détails : [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Construire depuis les sources

### Prérequis

- Node.js 22.22.2+ ou 24.15+
- Rust stable ≥ 1.92
- CMake 3.20+
- macOS : Xcode Command Line Tools
- Windows : Visual Studio 2022 ou Build Tools + C++ (ou Docker pour le cross-build)
- Un GGUF Olala pour tester l'app

### Développement

À faire une fois : les dépendances, `llama-server` et le Python embarqué. Le fork
de llama.cpp est trouvé tout seul s'il est à côté d'Agion.

```bash
git clone https://github.com/OVHai-LLM/llama.cpp ../llama.cpp-olala
npm ci
./scripts/build-llama.sh      # Windows : .\scripts\build-llama.ps1 -LlamaRepo ..\llama.cpp-olala
npm run prepare:python
```

Puis, à chaque fois :

```bash
npm run app:dev
```

### Build macOS

Après la préparation ci-dessus :

```bash
npm run app:build
```

Le script prépare le runtime Python embarqué, construit le frontend et Tauri,
signe l'app en ad-hoc et reconstruit le DMG.

### Build Windows

Sous Windows :

```powershell
.\scripts\build-llama.ps1 -LlamaRepo C:\src\llama.cpp-olala
npm run app:build
```

Ou cross-compilé depuis macOS dans Docker :

```bash
./release/build-windows.sh /chemin/vers/llama.cpp-olala
```

Voir [docs/WINDOWS.md](docs/WINDOWS.md) et le guide
[docs/PYTHON.md](docs/PYTHON.md).

### Tests

```bash
npm run test:rust
npm run build
```

## Structure du dépôt

```text
src/components/       interface React (chat, layout, settings, overlays, ui)
src/hooks/            état du run, thème, notifications
src/styles/           jetons de design et feuilles par zone
src-tauri/src/agent/  boucle agent et prompt système
src-tauri/src/tools/  catalogue des outils et leurs implémentations
src-tauri/src/        config, client LLM, contexte, sessions, serveur llama.cpp
docs/                 architecture, Python/Office, Windows, captures
release/              scripts Docker/NSIS et packaging
scripts/              build, packaging, runtime Python
```

## Documentation

- [Architecture](docs/ARCHITECTURE.md)
- [Python et Office](docs/PYTHON.md)
- [Build Windows](docs/WINDOWS.md)
- [Sécurité](SECURITY.md)
- [Changelog](CHANGELOG.md)

## Limites connues

- Pas de vision : l'agent ne voit pas les captures, il s'appuie sur les contrôles
  structurels. L'utilisateur juge le rendu visuel.
- Le sandbox Windows (AppContainer) est désactivé par défaut. Dans le shell
  sandboxé, `dir` et `cd` échouent et les variables `for` s'écrivent `%%i`
  (voir [docs/WINDOWS.md](docs/WINDOWS.md)).
- Le mode GBNF est opt-in et local ; il remplace les tool calls natifs par un
  envelope JSON (`{"tool":...}` / `{"answer":...}`). Les tool calls natifs
  restent le mode par défaut. Il n'a pas encore été validé avec le modèle réel.
- Le LSP nécessite le serveur de langage installé (rust-analyzer, tsls, pyright,
  gopls, clangd) ; `diagnostics` reste le fallback de build.
- L'index projet est lexical (BM25), pas encore un index d'embeddings.
- Les aperçus Office utilisent LibreOffice, QuickLook ou Chrome/Edge selon la
  plateforme ; sans moteur de rendu, les contrôles restent disponibles.
- Le contrôle de la souris et du clavier ne marche que sous Windows, sur l'écran
  principal. Un programme lancé en administrateur l'ignore.
- Une copie git part du dernier commit : elle n'a ni les changements non commités ni les
  fichiers ignorés (`node_modules`). Elle est refusée avec le bac à sable.
- L'installateur Windows est cross-compilé et doit être testé sur une machine
  Windows avant une diffusion large.
- Les tâches planifiées ne partent que si Agion tourne. Deux réglages de
  Général évitent d'y penser : le lancer à l'ouverture de session, et le
  garder actif quand la fenêtre est fermée. Une tâche manquée est lancée une
  fois au retour.
- Le modèle n'est pas distribué avec l'application.

## Licence

[MIT](LICENSE). Les composants tiers et les poids Olala conservent leurs
licences respectives ; voir [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
