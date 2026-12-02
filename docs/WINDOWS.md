# Construire l'installateur Windows depuis macOS

Agion cross-compile l'installateur Windows sur un Mac Apple Silicon, dans un
conteneur Linux amd64. Aucune machine Windows ni GitHub Actions n'est nécessaire.

Chaîne :

- `release/Dockerfile` : image `linux/amd64` avec Rust, **cargo-xwin** (CRT + SDK
  Microsoft), clang/lld, **MinGW-w64 posix**, CMake/Ninja, Node, Tauri CLI et NSIS.
- `release/windows.sh` :
  1. compile `llama-server.exe` en MinGW statique (OpenMP désactivé, cible
     Windows 10) ;
  2. construit le frontend ;
  3. compile l'application Tauri avec `cargo-xwin` (`tauri build --no-bundle`) ;
  4. fabrique l'installateur NSIS per-user avec `release/installer.nsi`
     (WebView2 bootstrapper inclus, raccourcis, désinstalleur, registre).
- `release/build-windows.sh` : lance Docker avec les caches persistants
  (`agion-release-cargo`, `agion-release-target`, `agion-release-cache`,
  `agion-release-node`).

## Commande

```bash
./release/build-windows.sh /chemin/vers/llama.cpp-olala
```

Sortie :

```
release/Agion-Windows-x64-Setup.exe
```

Puis, pour le zip universel macOS + Windows :

```bash
npm run app:build
./scripts/package-universal.sh /chemin/vers/Olala-q5_k_m.gguf
```

## Détails et limites

- Docker Desktop doit accepter `--platform linux/amd64` (émulation/QEMU ou
  Rosetta). Le premier build télécharge le CRT/SDK Microsoft (~1 Go) et compile
  cargo-xwin ; compter 15–30 min. Les builds suivants réutilisent les volumes.
- Docker Desktop est souvent limité à 8 Go : le script compile avec **2 jobs**
  (`JOBS=2`). Augmente `JOBS` si tu alloues plus de mémoire.
- Le serveur MinGW utilise **posix threads** (`x86_64-w64-mingw32-g++-posix`).
  Le thread model `win32` de MinGW n'a pas `std::mutex`.
- `cpp-httplib` exige `_WIN32_WINNT=0x0A00` (Windows 10), alors que les headers
  MinGW n'ont pas `THREAD_POWER_THROTTLING_STATE`. `release/windows.sh` copie la
  source dans `/cache/llama-src` et neutralise **uniquement** ce bloc
  d'optimisation (sans impact fonctionnel).
- Le CLI Tauri Linux n'expose pas NSIS (`deb/rpm/pacman/appimage`). Le `.exe`
  Tauri est donc produit avec `--no-bundle`, puis empaqueté par notre script NSIS.
- `llama-server.exe` est **statique** : seules les DLL système (KERNEL32,
  msvcrt, WS2_32, etc.) sont importées. Vérification :
  `x86_64-w64-mingw32-objdump -p llama-server.exe | grep "DLL Name"`.
- Les outils Word/Excel/PowerPoint reposent sur un **runtime Python 3.12
  autonome embarqué** dans l'installateur, avec python-docx, openpyxl,
  python-pptx, Pillow, PyMuPDF et mammoth. Aucune installation Python séparée
  n'est nécessaire. Le runtime est copié dans `$INSTDIR\python` et correspond
  au `resource_dir()` de Tauri sous Windows.
- Le sandbox Python/shell utilise **AppContainer / Windows Sandbox API** via
  `sandboxrs-windows` ; il est compilé mais n'a pas encore été exécuté sur une
  machine Windows. En cas d'indisponibilité, l'outil échoue explicitement : le
  sandbox peut être désactivé dans les réglages.
- L'installateur et l'application ne sont **pas signés**. SmartScreen peut
  afficher un avertissement.
- L'installateur a été compilé et son contenu vérifié (app + serveur + WebView2),
  mais **l'application n'a pas été exécutée sur une machine Windows** dans cet
  environnement. Un test de fumée sur Windows 10/11 reste recommandé.

## Alternative native Windows

Les scripts historiques restent disponibles pour un build natif :
`scripts\build-llama.ps1` puis `npm run app:build` (Visual Studio 2022 + CMake +
WebView2). L'installateur Tauri officiel est alors dans
`src-tauri\target\release\bundle\nsis\`.
