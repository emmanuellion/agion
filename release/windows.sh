#!/bin/sh
# Runs inside release/Dockerfile (linux/amd64). Builds:
#   - llama-server.exe (MinGW, static, CPU)
#   - Agion Windows NSIS installer (cargo-xwin + Tauri)
# Output: /src/release/Agion_*_x64-setup.exe
set -eu

ROOT=/src
JOBS=${JOBS:-2}
# Docker Desktop often has ~8 GB: limit parallelism to avoid cc1plus OOM.
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2}
export CMAKE_BUILD_PARALLEL_LEVEL=${CMAKE_BUILD_PARALLEL_LEVEL:-$JOBS}
TARGET=x86_64-pc-windows-msvc
LLAMA_SRC=${LLAMA_SRC:-/llama}
if [ ! -f "$LLAMA_SRC/CMakeLists.txt" ]; then
  LLAMA_SRC=/cache/llama-src
  if [ ! -f "$LLAMA_SRC/CMakeLists.txt" ]; then
    echo "==> Clone llama.cpp (Olala)"
    git clone --depth 1 https://github.com/OVHai-LLM/llama.cpp.git "$LLAMA_SRC"
  fi
fi

# Work on a writable copy (the checkout is mounted read-only and contains
# multi-GB GGUF files we do not need).
LLAMA_WORK=/cache/llama-src
if [ ! -f "$LLAMA_WORK/CMakeLists.txt" ] || [ ! -f "$LLAMA_WORK/common/build-info.cpp.in" ]; then
  echo "==> Copy llama.cpp source (without GGUF/build/.git)"
  rm -rf "$LLAMA_WORK"
  mkdir -p "$LLAMA_WORK"
  tar -C "$LLAMA_SRC" --exclude='*.gguf' --exclude='./build*' --exclude='.git' -cf - . \
    | tar -C "$LLAMA_WORK" -xf -
fi
# MinGW-w64 lacks THREAD_POWER_THROTTLING_STATE (a performance-only tweak).
# cpp-httplib, however, requires Windows 10 APIs. Keep _WIN32_WINNT=0x0A00 and
# disable just this ggml block.
sed -i 's/#if _WIN32_WINNT >= 0x0602/#if 0/' "$LLAMA_WORK/ggml/src/ggml-cpu/ggml-cpu.c"

echo "==> Build llama-server.exe (MinGW, static)"
LLAMA_BUILD=/cache/llama-win-10b
cmake -S "$LLAMA_WORK" -B "$LLAMA_BUILD" -G Ninja \
  -DCMAKE_SYSTEM_NAME=Windows \
  -DCMAKE_SYSTEM_PROCESSOR=x86_64 \
  -DCMAKE_C_COMPILER=x86_64-w64-mingw32-gcc-posix \
  -DCMAKE_CXX_COMPILER=x86_64-w64-mingw32-g++-posix \
  -DCMAKE_RC_COMPILER=x86_64-w64-mingw32-windres \
  -DCMAKE_BUILD_TYPE=Release \
  -DBUILD_SHARED_LIBS=OFF \
  -DLLAMA_CURL=OFF \
  -DLLAMA_OPENSSL=OFF \
  -DLLAMA_BUILD_TESTS=OFF \
  -DLLAMA_BUILD_EXAMPLES=OFF \
  -DLLAMA_BUILD_TOOLS=ON \
  -DLLAMA_BUILD_SERVER=ON \
  -DLLAMA_BUILD_UI=OFF \
  -DLLAMA_USE_PREBUILT_UI=OFF \
  -DGGML_METAL=OFF \
  -DGGML_NATIVE=OFF \
  -DGGML_OPENMP=OFF \
  -DCMAKE_C_FLAGS="-D_WIN32_WINNT=0x0A00" \
  -DCMAKE_CXX_FLAGS="-D_WIN32_WINNT=0x0A00" \
  -DCMAKE_EXE_LINKER_FLAGS="-static -static-libgcc -static-libstdc++"

mkdir -p "$LLAMA_BUILD/tools/ui/dist"
for f in index.html manifest.webmanifest sw.js build.json version.json \
         bundle.agion.js bundle.agion.css workbox.agion.js; do
  [ -f "$LLAMA_BUILD/tools/ui/dist/$f" ] || \
    printf '/* Agion: embedded web UI disabled */\n' > "$LLAMA_BUILD/tools/ui/dist/$f"
done
cmake --build "$LLAMA_BUILD" --target llama-server -j "$JOBS"

mkdir -p "$ROOT/src-tauri/binaries"
cp "$LLAMA_BUILD/bin/llama-server.exe" \
   "$ROOT/src-tauri/binaries/llama-server-$TARGET.exe"

echo "==> Frontend"
cd "$ROOT"
npm ci --no-audit --no-fund
npm run build

echo "==> Runtime Python Windows"
node scripts/stage-python.mjs windows

# Tauri invokes the runner as "<runner> build ..."; cargo-xwin is a cargo
# subcommand, so expose a tiny wrapper.
printf '#!/bin/sh\nexec cargo xwin "$@"\n' > /usr/local/bin/cargo-xwin-runner
chmod +x /usr/local/bin/cargo-xwin-runner

# WebView2 bootstrapper (optional, downloaded here if the image lacks it).
if [ ! -f /opt/webview2/MicrosoftEdgeWebview2Setup.exe ]; then
  mkdir -p /opt/webview2
  curl -fsSL -o /opt/webview2/MicrosoftEdgeWebview2Setup.exe \
    "https://go.microsoft.com/fwlink/p/?LinkId=2124703" || true
fi

# sandboxrs-windows emits some import libraries with capitalized names
# (Userenv.lib, Advapi32.lib) while the Linux cross SDK ships lowercase files.
# lld-link is case-sensitive on Linux, so provide both spellings.
SDK_LIB_DIR="$(find /cache/xwin -path '*/sdk/lib/um/x86_64/userenv.lib' -printf '%h\n' 2>/dev/null | head -1)"
if [ -n "$SDK_LIB_DIR" ]; then
  for pair in userenv:Userenv advapi32:Advapi32; do
    lower=${pair%%:*}
    upper=${pair##*:}
    if [ -f "$SDK_LIB_DIR/$lower.lib" ] && [ ! -e "$SDK_LIB_DIR/$upper.lib" ]; then
      ln -s "$lower.lib" "$SDK_LIB_DIR/$upper.lib" || true
    fi
  done
fi

echo "==> Tauri Windows build (cargo-xwin, no bundle)"
# The Linux Tauri CLI does not expose NSIS; we build the installer ourselves.
tauri build \
  --runner cargo-xwin-runner \
  --target "$TARGET" \
  --no-bundle

APP_EXE="/target/$TARGET/release/agion.exe"
[ -f "$APP_EXE" ] || { echo "agion.exe introuvable : $APP_EXE" >&2; exit 1; }

echo "==> NSIS installer"
STAGE=/tmp/agion-win
rm -rf "$STAGE" && mkdir -p "$STAGE"
cp "$APP_EXE" "$STAGE/agion.exe"
cp "$ROOT/src-tauri/binaries/llama-server-$TARGET.exe" "$STAGE/llama-server.exe"
cp "$ROOT/src-tauri/icons/icon.ico" "$STAGE/icon.ico"
cp -R "$ROOT/src-tauri/resources/python" "$STAGE/python"
if [ -f /opt/webview2/MicrosoftEdgeWebview2Setup.exe ]; then
  cp /opt/webview2/MicrosoftEdgeWebview2Setup.exe "$STAGE/"
fi
cp "$ROOT/release/installer.nsi" "$STAGE/installer.nsi"
(cd "$STAGE" && makensis -V2 installer.nsi)
[ -f "$STAGE/Agion-Windows-x64-Setup.exe" ] || {
  echo "L'installateur NSIS n'a pas été produit" >&2; exit 1;
}
mkdir -p "$ROOT/release"
cp "$STAGE/Agion-Windows-x64-Setup.exe" "$ROOT/release/Agion-Windows-x64-Setup.exe"

echo "==> Installer:"
ls -lh "$ROOT/release/Agion-Windows-x64-Setup.exe"
