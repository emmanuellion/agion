# Changelog

Toutes les évolutions notables d'Agion sont documentées ici.

## [Unreleased]

### Modifié

- Interface réécrite : fil de discussion sans cartes, appels d'outils en lignes
  repliables, sélecteurs de modèle, de réflexion et de validation sous la zone
  de saisie, réglages réorganisés, thème du système.
- Outils déclarés dans un catalogue unique (`tools/catalog.rs`).
- Prompt système raccourci et assemblé selon les outils disponibles.
- Défauts : température 0,3, 4096 tokens de réponse, 40 étapes, réflexion
  moyenne, résultats d'outils plafonnés à 16 000 caractères.
- La fenêtre de contexte d'un profil API lui est propre.

### Corrigé

- Une tâche qui lit plusieurs fichiers ne dépasse plus le contexte du modèle
  local : les anciens résultats d'outils du tour en cours sont raccourcis.
- Annuler une action Python, shell ou patch ne supprime plus les fichiers
  ajoutés depuis. Une action trop volumineuse pour être sauvegardée est
  signalée au lieu d'annuler une modification plus ancienne.
- Le ménage des sauvegardes supprime les plus anciennes, plus les plus petites.
- Un déplacement s'annule en une seule fois.
- `browse` refuse les adresses locales et privées, et Chrome garde son bac à
  sable. Son profil temporaire est supprimé après chaque appel.
- L'outil `git` n'exécute plus les programmes déclarés par un dépôt
  (`core.fsmonitor`, `textconv`).
- Renommer une conversation est désactivé pendant une tâche, et deux
  enregistrements d'une même session n'utilisent plus le même fichier temporaire.
- Les aperçus de plus de 30 jours et les anciens journaux du serveur sont
  supprimés au démarrage.
- La liste des outils des réglages suit les interrupteurs avant enregistrement.

- L'adresse d'une API était suivie de `/v1/chat/completions` même quand elle
  contenait déjà `/v1`.

- Une relecture après modification renvoyait le contenu en cache.
- `office_create` n'était jamais proposé au modèle.
- `recall` demandait une approbation comme une commande shell.
- `git diff` ne renvoyait que les statistiques.

### Ajouté

- Outils `update_plan`, `delegate`, `read_document`, `download_file`.
- Activation outil par outil dans les réglages.
- Nouveaux essais automatiques quand le modèle ne répond pas, et repli quand
  une API refuse un paramètre (`max_tokens`, `reasoning_effort`, `temperature`).
- Refaire une réponse, renommer une conversation.
- Préréglage DeepSeek et option par profil pour renvoyer la réflexion au modèle.

- Backend de modèle interchangeable : llama.cpp local ou API compatible OpenAI.
- Validation JSON Schema des arguments d'outils, réparation JSON et retry.
- Comptage de tokens, compaction par résumés et indicateur de contexte.
- Mémoire longue durée locale (`remember`, `recall`, `forget`) avec plafonds.
- Instructions projet via `AGION.md` / `AGENTS.md`.
- Sauvegarde et `undo_last` pour les mutations fichiers.
- Sandbox macOS Seatbelt pour Python et shell.
- Outil `git` en lecture seule (status, diff, log).
- Outils `apply_patch` et `run_tests`.
- Sandbox Windows AppContainer / Windows Sandbox API.
- Mode plan, recherche projet BM25, navigateur headless.
- Outils `run_tests`, `diagnostics`, `office_create`, `lsp_diagnostics`.
- Jeu de 30 tâches d'évaluation (`evals/tasks.json`).
- Liste d'autorisation des domaines web.
- Profils API multiples (OpenAI, Ollama, LM Studio, llama.cpp, vLLM), test de
  connexion, découverte `/v1/models` et sélecteur de modèle dans la topbar.
- Allowlist de chemins supplémentaires.
- Skills éditables, mode simple/expert, palette de commandes et lien API dans
  l'onboarding.
- Mode optionnel GBNF/envelope JSON pour les modèles locaux.
- Diff dans la modale d'approbation, recherche de sessions.
- Expurgation des secrets dans l'audit.

## [0.1.0] - 2026-12-02

### Ajouté

- Application Tauri 2 (macOS / Windows) avec interface React.
- Agent local Olala via llama.cpp, serveur local et clé API éphémère.
- Outils fichiers, recherche web, approbations et audit local.
- Mode de travail confiné à un espace de travail.
- Thèmes clair/sombre et sélecteur d'autorisations dans le chat.
- Chemins cliquables : Finder/Explorateur pour les dossiers, application par
  défaut pour les fichiers.
- Runtime Python 3.12 autonome embarqué (macOS et Windows), avec
  `python-docx`, `openpyxl`, `python-pptx`, `Pillow`, `PyMuPDF` et `mammoth`.
- Outils `run_python`, `python_setup` et `inspect_artifact`.
- Contrôles structurels et aperçus PNG des livrables dans le chat.
- Import automatique du modèle GGUF et démarrage du serveur.

### Sécurité

- Approbations pour les écritures, suppressions et commandes.
- Confirmation avant l'ouverture de fichiers exécutables.
- Traitement des résultats web comme données non fiables.
- Aucune télémétrie.

### Limites

- Pas de vision ni de contrôle GUI.
- Installateur Windows cross-compilé, non exécuté dans l'environnement de build.
- Modèle non inclus dans le dépôt ni dans la release.

[0.1.0]: https://github.com/emmanuellion/agion/releases/tag/v0.1.0
