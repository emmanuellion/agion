Ce dossier contient les binaires empaquetés (sidecars Tauri) : `llama-server`, et sur macOS
`whisper-worker`, le moteur de la dictée.

Chaque fichier doit être nommé avec le triple cible Rust, par exemple :
  - macOS Apple Silicon : llama-server-aarch64-apple-darwin
  - macOS Intel        : llama-server-x86_64-apple-darwin
  - Windows x64        : llama-server-x86_64-pc-windows-msvc.exe
  - macOS, dictée      : whisper-worker-aarch64-apple-darwin

Utilisez `scripts/build-llama.sh` (macOS/Linux) ou `scripts/build-llama.ps1`
(Windows), et `scripts/build-whisper.sh` pour la dictée sur macOS, ou laissez la CI s'en charger. Les binaires ne sont pas versionnés.
