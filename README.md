# Agion

**Un assistant de bureau local pour macOS et Windows, propulsé par le modèle Olala 7A1B et llama.cpp.**

Agion lance `llama-server` en arrière-plan, se connecte à son API compatible OpenAI, et donne au modèle des outils réels : lire, écrire, modifier, déplacer et supprimer des fichiers, chercher sur Internet, lire des pages web et — en option — exécuter des commandes shell. Tout reste sur la machine ; aucune conversation ne part vers un service tiers.

![Agion](public/icon.png)

## Aperçu

| Thème sombre | Thème clair |
|---|---|
| ![Agion en thème sombre](docs/screenshots/chat-dark.png) | ![Agion en thème clair](docs/screenshots/chat-light.png) |

L'autorisation de l'agent se règle directement sous la zone de saisie :

![Sélecteur d'autorisations](docs/screenshots/permissions-dark.png)

Les chemins de fichiers et dossiers sont soulignés et cliquables :

![Chemins cliquables](docs/screenshots/paths-dark.png)

Après une génération, `inspect_artifact` affiche les contrôles structurels et
un aperçu du livrable directement dans le chat :

![Contrôles et aperçu d'un livrable](docs/screenshots/artifact-dark.png)

## Sommaire

- [Fonctionnalités](#fonctionnalités)
- [Architecture](#architecture)
- [Démarrage rapide](#démarrage-rapide)
- [Choisir et préparer le modèle](#choisir-et-préparer-le-modèle)
- [Construire l'application](#construire-lapplication)
- [Outils et approbations](#outils-et-approbations)
- [Sécurité](#sécurité)
- [Développement](#développement)
- [Tests](#tests)
- [Dépannage](#dépannage)
- [Limites connues](#limites-connues)

## Fonctionnalités

- **100 % local** — le modèle, l'historique et les clés API restent sur le poste.
- **Olala 7A1B** — architecture hybride Mamba3-MIMO / attention / MoE servie par le fork `llama.cpp-olala`.
- **Chat en streaming** — raisonnement (`reasoning_content`) repliable, réponses Markdown, appels d'outils visibles.
- **12 outils** — fichiers, recherche locale, recherche web, lecture de pages, commandes (opt-in).
- **Approbations** — trois modes : tout demander, sûr par défaut, tout autoriser.
- **Autorisations rapides** — le mode se change directement sous la zone de saisie ou dans les réglages.
- **Thèmes clair/sombre** — préférence persistée, appliquée dès le démarrage.
- **Chemins cliquables** — les chemins de fichiers et dossiers dans les réponses sont soulignés : un clic ouvre le Finder/Explorateur ou l'application par défaut.
- **Python & Office inclus** — runtime Python 3.12 autonome + `run_python` pour générer et modifier des fichiers Word, Excel et PowerPoint avec python-docx, openpyxl, python-pptx, PyMuPDF et mammoth, sans installation Python séparée.
- **Contrôles et aperçus** — `inspect_artifact` vérifie la structure des livrables et affiche les contrôles + aperçus PNG dans le chat, sans vision.
- **Espace de travail** — les chemins sont confinés à un dossier choisi, avec résolution des liens symboliques.
- **Sessions persistantes** — historique JSON et titres automatiques.
- **Journal d'audit** — chaque outil et chaque décision d'approbation sont consignés.
- **Serveur supervisé** — démarrage, logs, redémarrage et arrêt depuis l'interface.
- **Cycle de vie robuste** — instance unique, arrêt propre sur SIGTERM/Ctrl+C, nettoyage d'un serveur orphelin après un crash.
- **Empaquetage** — Tauri 2 : `.dmg`/`.app` sur macOS, installateur NSIS sur Windows.
- **Distribution autonome** — import automatique du GGUF placé à côté de l'installateur, y compris par lien physique.

## Architecture

```
┌────────────────────────────── WebView (React + TypeScript) ───────────────────────────────┐
│  Chat · streaming SSE · cartes d'outils · modales d'approbation · réglages · sessions    │
└───────────────────────────────────────▲───────────────────────────────────────────────────┘
                                        │ commandes Tauri + événements
┌───────────────────────────────────────┴───────────────────────────────────────────────────┐
│                                   Backend Rust (Tauri)                                    │
│                                                                                           │
│  commands.rs      commandes IPC, hôte d'agent, approbations, audit                        │
│  agent.rs         boucle agent : LLM → outils → résultats → LLM, garde-fous               │
│  llm.rs           client OpenAI-compatible, parsing SSE et tool_calls                     │
│  tools/           fichiers, recherche, web, shell                                          │
│  security.rs      résolution des chemins, confinement, symlinks                           │
│  server.rs        supervision du processus llama-server                                   │
│  sessions.rs      messages, budget de contexte, persistance JSON                          │
└───────────────────────────────────────▲───────────────────────────────────────────────────┘
                                        │ HTTP local (127.0.0.1)
┌───────────────────────────────────────┴───────────────────────────────────────────────────┐
│                               llama-server (sidecar empaqueté)                            │
│                    modèle Olala .gguf · template de chat · parseur Olala                   │
└───────────────────────────────────────────────────────────────────────────────────────────┘
```

Détails de conception : [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Python et Office : [docs/PYTHON.md](docs/PYTHON.md). Modèle de menaces : [SECURITY.md](SECURITY.md).

## Distribution prête à envoyer

Un zip **universel macOS + Windows** est généré dans :

```
release/Agion-0.1.0-Universal.zip   (~5,8 Gio)
```

Il contient :

```
Agion-0.1.0-Universal/
  Agion_0.1.0_aarch64.dmg          (macOS Apple Silicon)
  Agion-Windows-x64-Setup.exe      (Windows 10/11 x64, NSIS)
  models/Olala-v1.0-mini-7A1B-q5_k_m.gguf
  LISEZMOI.txt
  SHA256SUMS.txt
```

Le destinataire extrait le zip dans Téléchargements (ou Bureau/Documents),
installe la version de sa plateforme, puis lance Agion. Au premier démarrage,
l'app **détecte et importe automatiquement** le `.gguf`, puis démarre le serveur.
L'import crée un lien physique dans les données d'Agion : le dossier extrait peut
être supprimé après le premier lancement. Le q5_k_m tourne à ~70 t/s sur CPU
(M5 Pro) et convient à 8 Go de RAM (mode faible RAM automatique) comme à 16 Go.

Les outils **Word/Excel/PowerPoint** sont prêts sans installation : un runtime
Python 3.12 autonome et les bibliothèques Office sont **inclus dans l'app**
(macOS et Windows). Voir [docs/PYTHON.md](docs/PYTHON.md).

Le `.exe` Windows est **cross-compilé depuis macOS** dans un conteneur Linux
amd64 (Docker + `cargo-xwin` + MinGW + NSIS), voir
[docs/WINDOWS.md](docs/WINDOWS.md) :

```bash
./release/build-windows.sh /chemin/vers/llama.cpp-olala
./scripts/package-universal.sh /chemin/vers/Olala-q5_k_m.gguf
```

SHA-256 du zip :

```
093125f1bd2a2dd81ba4171cf7620b5e28ffb9722d70e19e1e68660f58efadc0
```

> Le zip de distribution est dans `release/` et n'est pas versionné. Les poids
> Olala sont privés : vérifie que tu as le droit de les redistribuer.
> Le parcours macOS (extraction, import auto, démarrage, chat) est testé. L'installateur
> Windows est compilé et son contenu vérifié, mais pas encore exécuté sur une machine
> Windows : fais un test de fumée avant diffusion large.

## Démarrage rapide

### Prérequis

| Outil | Version | macOS | Windows |
|---|---|---|---|
| Node.js | ≥ 20 | oui | oui |
| Rust | stable | oui | oui |
| CMake | ≥ 3.20 | `brew install cmake` | installateur CMake |
| Compilateur | Xcode CLT | Xcode CLT (`xcode-select --install`) | Visual Studio 2022 + C++ (ou Docker pour le cross-build) |
| Modèle | GGUF Olala | voir ci-dessous | voir ci-dessous |

### 1. Compiler `llama-server` (une fois)

Le checkout du fork Olala doit être présent (par défaut Agion cherche `../llama.cpp-olala`, `../brl/llama.cpp-olala` ou `~/Documents/git/brl/llama.cpp-olala`) :

```bash
LLAMA_REPO=/chemin/vers/llama.cpp-olala ./scripts/build-llama.sh
```

Le script produit un binaire **statique** (sans dépendance Homebrew) et le copie dans :

```
src-tauri/binaries/llama-server-<triple-cible>
```

Sur Windows, dans un terminal « x64 Native Tools » ou avec CMake dans le `PATH` :

```powershell
.\scripts\build-llama.ps1 -LlamaRepo C:\src\llama.cpp-olala
```

> Les binaires ne sont pas versionnés. La CI les construit pour chaque plateforme.

### 2. Lancer en développement

```bash
npm install
npm run app:dev
```

Au premier lancement, Agion affiche l'assistant d'installation :

1. choisis le fichier `.gguf` d'Olala ;
2. choisis un dossier de travail ;
3. clique sur **Lancer Agion**.

Le serveur démarre sur `127.0.0.1` (port 18080 par défaut, ou le suivant libre) et l'interface se connecte automatiquement.

### 3. Construire l'application

```bash
npm run app:build
```

Artefacts :

- macOS : `src-tauri/target/release/bundle/dmg/Agion_0.1.0_aarch64.dmg` et `.app` ;
- Windows : `src-tauri/target/release/bundle/nsis/Agion_0.1.0_x64-setup.exe`.

La CI GitHub Actions (`.github/workflows/build.yml`) est configurée pour construire les deux plateformes sur tag `v*` ou manuellement. Elle n'a pas été exécutée dans cet environnement ; pour Windows, voir [docs/WINDOWS.md](docs/WINDOWS.md). Renseigne éventuellement les variables de dépôt `LLAMA_REPO` / `LLAMA_REF` et le secret `LLAMA_REPO_TOKEN` si le fork Olala est privé.

## Choisir et préparer le modèle

Agion **n'embarque pas** les poids (13 Go en bf16) : choisis un fichier GGUF existant.

| Matériel | Fichier recommandé | Remarques |
|---|---|---|
| **Tous (recommandé)** | `Olala-v1.0-mini-7A1B-q5_k_m.gguf` (~5,6 Gio) | CPU, ~70 t/s sur M5 Pro ; fonctionne sur 8 Go avec mode faible RAM ; pas de NaN Metal |
| Mac Apple Silicon 24 Go+ | `Olala-v1.0-mini-7A1B-bf16.gguf` (12,7 Gio) | Metal, qualité maximale ; ~59 t/s mesuré |
| 8 Go de RAM | q5_k_m + `--lazy-mode` | experts lus sur le SSD ; activé automatiquement à l'import |
| CPU, qualité maximale | `olala-q6_k.gguf` | plus lent que q5_k_m sur ce modèle |

La quantization d'Olala est délicate (activations outliers). Utilise toujours les surcharges indiquées dans `docs/olala.md` du fork :

```bash
SAFE="--tensor-type ffn_latent_up=bf16 --tensor-type ffn_up_exps=q8_0"
./build/bin/llama-quantize --imatrix olala.imatrix $SAFE olala-bf16.gguf olala-q5_k_m.gguf q5_k_m
```

Vérifie qu'un GGUF n'est pas tronqué (un fichier q6_k de quelques centaines de Mo au lieu de ~5,9 Gio est incomplet) :

```bash
./build/bin/llama-gguf mon-modele.gguf r > /dev/null
```

Dans Agion, le modèle se choisit dans **Réglages → Modèle & serveur**, ou via l'assistant du premier lancement. Les fichiers `.gguf` présents dans `~/Downloads`, `~/Documents`, `~/Models` et le dossier `models/` d'Agion sont détectés automatiquement.

## Construire l'application

### macOS

```bash
LLAMA_REPO=/chemin/vers/llama.cpp-olala ./scripts/build-llama.sh
npm install
npm run app:build
```

Le binaire est signé ad hoc. Pour distribuer hors de ton Mac, signe et notarise avec ton compte Apple Developer (`APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_TEAM_ID`). Sans signature, macOS demande un clic droit → **Ouvrir** au premier lancement.

### Windows depuis macOS (Docker)

Le build Windows est cross-compilé dans un conteneur Linux amd64, sans machine
Windows :

```bash
./release/build-windows.sh /chemin/vers/llama.cpp-olala
```

Cela construit `llama-server.exe` (MinGW statique), l'application Rust avec
`cargo-xwin`, puis un installateur NSIS per-user avec WebView2. Sortie :

```
release/Agion-Windows-x64-Setup.exe
```

Prérequis : Docker Desktop (avec support linux/amd64), ~10 Go de libre pour les
caches. Détails : [docs/WINDOWS.md](docs/WINDOWS.md). L'installateur n'est pas
signé : SmartScreen peut afficher un avertissement.

### Personnaliser le binaire

| Variable | Effet |
|---|---|
| `AGION_LLAMA_SERVER` | chemin explicite vers `llama-server` (prioritaire) |
| `LLAMA_REPO` | checkout Olala pour le script de build |
| `JOBS` | parallélisme de compilation |
| `LLAMA_CMAKE_ARGS` | arguments CMake supplémentaires (CUDA, etc.) |

Au runtime, Agion cherche aussi `llama-server` à côté de l'exécutable, dans `Contents/MacOS`, `Contents/Resources/bin`, `src-tauri/binaries`, puis dans le `PATH`.

## Outils et approbations

| Outil | Action | Risque |
|---|---|---|
| `list_dir` | lister un dossier | lecture |
| `read_file` | lire un fichier texte (offset/limit) | lecture |
| `write_file` | créer/réécrire un fichier | écriture |
| `edit_file` | remplacer une chaîne exacte (garde-fou d'unicité) | écriture |
| `delete_path` | corbeille par défaut, suppression définitive sur demande | suppression |
| `move_path` | déplacer ou copier fichiers/dossiers | écriture |
| `make_dir` | créer un dossier | écriture |
| `find_files` | motif glob | lecture |
| `search_text` | regex dans les fichiers texte | lecture |
| `web_search` | DuckDuckGo, Brave, Tavily ou SearXNG | réseau |
| `fetch_url` | texte lisible d'une page HTTP(S) | réseau |
| `run_command` | commande shell (désactivé par défaut) | commande |

Modes d'approbation :

- **Sûr (recommandé)** : lectures et web automatiques ; écritures, suppressions, commandes et accès hors espace de travail demandent une validation.
- **Tout demander** : chaque appel passe par une modale.
- **Tout autoriser** : aucune modale. À réserver à un dossier jetable.

Les suppressions passent par la **corbeille** du système (`trash`), sauf demande explicite de suppression définitive. Chaque appel est journalisé dans `audit.jsonl`.

## Sécurité

- **Confinement** : tous les chemins sont résolus puis comparés au dossier de travail canonique. Les `..`, les liens symboliques et les liens cassés sont traités.
- **Hors espace de travail** : refusé par défaut ; activable dans les réglages, et chaque accès reste soumis à approbation.
- **Commandes shell** : désactivées par défaut, approbation obligatoire (sauf mode Tout autoriser).
- **Web** : seules les URL HTTP(S) publiques sont acceptées ; les adresses locales, privées, link-local et CGNAT sont refusées, y compris après redirection. Les résultats web sont traités comme des données non fiables.
- **Rendu** : Markdown sans HTML brut (`react-markdown`), images distantes non chargées, liens ouverts dans le navigateur.
- **Clés API** : stockées localement dans `config.json` (permissions `0600` sur Unix). Pas de trousseau système dans cette version.
- **Audit** : `audit.jsonl` conserve l'outil, le résumé, la durée, le résultat tronqué et les décisions d'approbation.

Détails et limites : [SECURITY.md](SECURITY.md).

## Développement

```bash
npm install
npm run dev          # frontend seul (http://localhost:1420)
npm run app:dev      # Tauri + frontend + backend
npm run build        # tsc + vite build
cargo test --manifest-path src-tauri/Cargo.toml
```

Structure :

```
src/                     React + TypeScript
  App.tsx                état global, événements, sessions
  components/            chat, outils, réglages, onboarding, serveur
  api.ts                 wrappers invoke Tauri
  types.ts               contrat IPC
src-tauri/src/
  agent.rs               boucle agent et garde-fous
  llm.rs                 client SSE, tool_calls, annulation
  tools/                 implémentation des 12 outils
  security.rs            PathGuard
  server.rs              cycle de vie llama-server
  sessions.rs            messages, trimming, persistance
  commands.rs            commandes Tauri, approbations
  state.rs, config.rs    état et préférences
scripts/                 build llama-server (sh/ps1)
docs/                    architecture
```

État applicatif (macOS) :

```
~/Library/Application Support/com.agion.app/
  config.json
  sessions/*.json
  logs/server-*.log
  audit.jsonl
  models/
```

Sous Windows : `%APPDATA%\com.agion.app\`.

## Tests

```bash
cargo test --manifest-path src-tauri/Cargo.toml
```

40 tests couvrent : confinement des chemins (dont symlinks), import et découverte des modèles, lecture/écriture/édition/recherche, parsing Markdown/HTML, parseur SSE, garde-fous d'approbation, trimming du contexte, arguments llama-server.

Test end-to-end avec le vrai modèle (serveur déjà lancé) :

```bash
# dans un terminal
./build/bin/llama-server -m Olala-v1.0-mini-7A1B-bf16.gguf -ngl 99 -fa 1 -c 8192 --port 18081

# dans un autre
AGION_TEST_SERVER=http://127.0.0.1:18081 \
  cargo test --manifest-path src-tauri/Cargo.toml live_agent_reads_a_file -- --ignored
```

Le test vérifie que le modèle appelle `read_file`, lit un fichier temporaire et répond avec son contenu.

## Dépannage

| Symptôme | Cause / solution |
|---|---|
| « llama-server introuvable » | lance `scripts/build-llama.sh` ou définis `AGION_LLAMA_SERVER`. |
| « failed to read tensor data » | GGUF tronqué : retélécharge-le. |
| NaN, `?????` ou sortie vide sur GPU | quantification sur Metal : utilise le bf16. |
| Serveur très lent | passe en q5_k_m sur CPU, `-t` = cœurs physiques, `-fa 1`, `-nr`. |
| « le serveur n'a pas répondu après 300s » | modèle trop gros / RAM insuffisante : baisse `-c`, active `--lazy-mode`, augmente le délai. |
| Port occupé | Agion choisit automatiquement le port libre suivant. |
| Le modèle boucle sur les outils | garde-fous intégrés (cache des appels identiques, répétition de réponse, dernière étape sans outils) ; baisse « Étapes maximum » dans les réglages. |
| macOS refuse d'ouvrir l'app | clic droit → Ouvrir, ou signe l'application. |
| Windows SmartScreen | « Informations complémentaires » → « Exécuter quand même » (binaire non signé). |
| Pas de `reasoning_content` | le GGUF a été converti sans `chat_template.jinja` ; reconvertis-le. |

## Limites connues

- Une seule génération à la fois (interface mono-utilisateur).
- Pas encore de lecture de PDF, d'images ou de pièces jointes.
- Le découpage/compaction du contexte se fait par tours entiers : les très longues conversations ne renvoient plus les échanges les plus anciens au modèle (ils restent affichés et stockés).
- Les clés API sont en clair dans le fichier de configuration (permissions restreintes).
- Le mode `--lazy-mode` est CPU uniquement.
- Windows : l'installateur est cross-compilé depuis macOS (Docker + cargo-xwin + MinGW + NSIS) et son contenu est vérifié, mais l'application n'a pas été exécutée sur une machine Windows dans cette version.
- Le modèle peut produire des appels d'outils inutiles ; les garde-fous limitent la boucle mais ne rendent pas un petit modèle parfaitement déterministe.

## Licence

MIT — voir [LICENSE](LICENSE). `llama.cpp` / `ggml` sont distribués sous MIT par leurs auteurs. Les poids d'Olala ne sont pas inclus et relèvent de leur propre licence.
