# Changelog

Toutes les évolutions notables d'Agion sont documentées ici.

## [Unreleased]

### Ajouté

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
