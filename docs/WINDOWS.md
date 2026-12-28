# Construire Agion sous Windows

## Build natif (Windows 10/11 x64)

Prérequis : Visual Studio 2022 ou Build Tools (C++ Desktop), CMake 3.20+
(`pip install cmake` suffit), Rust stable ≥ 1.92, Node.js 22.22.2+ ou 24.15+.

```powershell
npm ci
.\scripts\build-llama.ps1 -LlamaRepo C:\src\llama.cpp-olala
npm run app:build
```

- `build-llama.ps1` produit `src-tauri\binaries\llama-server-x86_64-pc-windows-msvc.exe`
  avec le CRT statique et sans OpenMP : seules les DLL système sont importées
  (`dumpbin /dependents` : KERNEL32, SHELL32, ADVAPI32, WS2_32). Aucun
  redistribuable VC++ n'est requis.
- `npm run app:build` (`scripts/app-build.mjs`) télécharge le runtime Python
  Windows avec `curl.exe`/`tar.exe` de Windows, installe les bibliothèques
  Office avec son propre pip, puis lance `tauri build`. Sorties :
  `src-tauri\target\release\bundle\nsis\Agion_<version>_x64-setup.exe` et
  `src-tauri\target\release\bundle\msi\Agion_<version>_x64_en-US.msi`.

Tests :

```powershell
npm test
npm run build
npm run test:rust   # inclut tests/windows_sandbox.rs (AppContainer réel)
```

`tests/windows_sandbox.rs` exécute les vrais outils `shell` et `run_python`
dans l'AppContainer : sortie, guillemets, dossier courant avec espace et
accent, code de sortie, écriture refusée hors workspace et dans `config.json`,
Python embarqué avec python-docx, réseau bloqué, autre espace de travail fermé.

## Cross-build depuis macOS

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
- Le sandbox Python/shell utilise **AppContainer**, lancé par
  `src-tauri/src/appcontainer.rs` (l'API Windows Sandbox n'est pas disponible sur
  Windows Famille). Validé sur Windows 11 Famille par `tests/windows_sandbox.rs`.
  Il reste désactivé par défaut. Accès accordés : workspace et dossier courant
  (lecture/écriture), `<données>\python-runs` (scripts et `TEMP` du sandbox),
  dossier du programme, et pour un environnement Python le Python d'origine
  (lecture). Le reste des données de l'app (`config.json`, sessions,
  sauvegardes) n'est pas accessible.
- Ces accès sont des permissions Windows posées **une fois** par dossier et
  gardées ensuite : une capacité par espace de travail, une pour les dossiers
  d'Agion. Jusqu'à la 0.2, chaque lancement en ajoutait une sur chaque fichier ;
  elles sont retirées au premier lancement dans le sandbox.
- Shell sandboxé : la commande s'exécute depuis un fichier batch (Windows
  entoure chaque argument de guillemets, ce que `cmd /C` interprète mal).
  Conséquences : syntaxe batch (`for %%i`), et `dir` / `cd` échouent
  (« Accès refusé ») car cmd interroge les dossiers parents. Utiliser
  `list_dir`, `for %%f in (*) do @echo %%f` ou Python.
- L'installateur et l'application ne sont **pas signés** tant que le secret
  `WINDOWS_SIGN_COMMAND` n'est pas défini (voir « Signature des installateurs »
  dans [ARCHITECTURE.md](ARCHITECTURE.md)). SmartScreen peut afficher un
  avertissement.
- Le build natif a été exécuté sur Windows 11 (installateurs NSIS et MSI,
  `llama-server.exe` statique, tests Rust dont le sandbox). Le cross-build
  Docker n'a pas été relancé après ces changements.
