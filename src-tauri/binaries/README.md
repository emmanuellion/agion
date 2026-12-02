Ce dossier contient le binaire `llama-server` empaqueté (sidecar Tauri).

Le fichier doit être nommé avec le triple cible Rust, par exemple :
  - macOS Apple Silicon : llama-server-aarch64-apple-darwin
  - macOS Intel        : llama-server-x86_64-apple-darwin
  - Windows x64        : llama-server-x86_64-pc-windows-msvc.exe

Utilisez `scripts/build-llama.sh` (macOS/Linux) ou `scripts/build-llama.ps1`
(Windows), ou laissez la CI s'en charger. Les binaires ne sont pas versionnés.
