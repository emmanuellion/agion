#!/usr/bin/env bash
# Builds a static llama-server from the Olala fork and copies it next to the
# Tauri app as a sidecar binary.
#
# Usage:
#   LLAMA_REPO=/path/to/llama.cpp-olala ./scripts/build-llama.sh
#   JOBS=8 ./scripts/build-llama.sh
#
# Env:
#   LLAMA_REPO        path to the Olala llama.cpp checkout (default: found
#                     beside Agion, else cloned there)
#   BUILD_DIR         build directory (default: <repo>/build-agion)
#   TARGET            Rust target triple (default: rustc host)
#   JOBS              parallel build jobs
#   LLAMA_CMAKE_ARGS  extra CMake arguments
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET="${TARGET:-$(rustc -vV | sed -n 's/^host: //p')}"
JOBS="${JOBS:-$( (sysctl -n hw.ncpu 2>/dev/null || nproc) )}"

if [[ -z "${LLAMA_REPO:-}" ]]; then
  for candidate in \
    "$ROOT/../llama.cpp-olala" \
    "$ROOT/../brl/llama.cpp-olala" \
    "$HOME/Documents/git/brl/llama.cpp-olala"; do
    if [[ -f "$candidate/CMakeLists.txt" ]]; then
      LLAMA_REPO="$candidate"
      break
    fi
  done
fi

if [[ -z "${LLAMA_REPO:-}" ]]; then
  LLAMA_REPO="$ROOT/../llama.cpp-olala"
  echo "==> Téléchargement de llama.cpp (Olala) dans $LLAMA_REPO"
  git clone --depth 1 https://github.com/OVHai-LLM/llama.cpp "$LLAMA_REPO"
fi

if [[ ! -f "$LLAMA_REPO/CMakeLists.txt" ]]; then
  echo "Erreur : LLAMA_REPO ne pointe pas vers un checkout de llama.cpp (Olala)." >&2
  echo "Exemple : LLAMA_REPO=$HOME/Documents/git/brl/llama.cpp-olala $0" >&2
  exit 1
fi

BUILD_DIR="${BUILD_DIR:-$LLAMA_REPO/build-agion}"
OUT_DIR="$ROOT/src-tauri/binaries"
OUT="$OUT_DIR/llama-server-$TARGET"
mkdir -p "$OUT_DIR"

CMAKE_ARGS=(
  -DCMAKE_BUILD_TYPE=Release
  -DBUILD_SHARED_LIBS=OFF
  -DLLAMA_CURL=OFF
  -DLLAMA_OPENSSL=OFF
  -DLLAMA_BUILD_TESTS=OFF
  -DLLAMA_BUILD_EXAMPLES=OFF
  -DLLAMA_BUILD_TOOLS=ON
  -DLLAMA_BUILD_SERVER=ON
  -DLLAMA_BUILD_UI=OFF
  -DLLAMA_USE_PREBUILT_UI=OFF
)

if [[ "$(uname -s)" == "Darwin" ]]; then
  if [[ "$TARGET" == x86_64-* ]]; then
    # The graphics chips of the Intel Macs are slower than their processor here.
    CMAKE_ARGS+=(-DGGML_METAL=OFF -DCMAKE_OSX_ARCHITECTURES=x86_64)
  else
    CMAKE_ARGS+=(-DGGML_METAL=ON -DGGML_METAL_EMBED_LIBRARY=ON)
  fi
  # Keep the bundle portable across the Macs of a same architecture.
  CMAKE_ARGS+=(-DGGML_NATIVE=OFF)
else
  # Runs on other computers than this one, with no library to install.
  CMAKE_ARGS+=(-DGGML_METAL=OFF -DGGML_NATIVE=OFF -DGGML_OPENMP=OFF)
  if [[ "$TARGET" == aarch64-* ]]; then
    # What the ARM servers of the clouds all have, several times faster.
    CMAKE_ARGS+=(-DGGML_CPU_ARM_ARCH=armv8.2-a+dotprod)
  fi
fi

# shellcheck disable=SC2206
if [[ -n "${LLAMA_CMAKE_ARGS:-}" ]]; then
  CMAKE_ARGS+=(${LLAMA_CMAKE_ARGS})
fi

# Same minimum as tauri.conf.json, whatever macOS builds it.
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-14.0}"
echo "==> Configuration de llama.cpp ($LLAMA_REPO)"
cmake -S "$LLAMA_REPO" -B "$BUILD_DIR" "${CMAKE_ARGS[@]}"

# Upstream validates a built web UI even with LLAMA_BUILD_UI=OFF. Agion embeds
# its own UI, so placeholder assets are enough to satisfy the check.
DIST="$BUILD_DIR/tools/ui/dist"
mkdir -p "$DIST"
for file in index.html manifest.webmanifest sw.js build.json version.json \
            bundle.agion.js bundle.agion.css workbox.agion.js; do
  if [[ ! -f "$DIST/$file" ]]; then
    printf '/* Agion: embedded llama.cpp web UI disabled */\n' > "$DIST/$file"
  fi
done

echo "==> Compilation de llama-server ($JOBS jobs)"
cmake --build "$BUILD_DIR" --target llama-server -j "$JOBS"

SERVER="$BUILD_DIR/bin/llama-server"
if [[ ! -x "$SERVER" ]]; then
  echo "Erreur : binaire introuvable : $SERVER" >&2
  exit 1
fi

cp "$SERVER" "$OUT"
chmod +x "$OUT"

if [[ "$(uname -s)" == "Darwin" ]]; then
  if otool -L "$OUT" | grep -qE '/opt/homebrew|/usr/local/opt'; then
    echo "Erreur : le binaire dépend encore de bibliothèques Homebrew :" >&2
    otool -L "$OUT" | grep -E '/opt/homebrew|/usr/local/opt' >&2
    echo "Vérifie -DLLAMA_OPENSSL=OFF et relance la compilation." >&2
    exit 1
  fi
fi

SIZE="$(du -h "$OUT" | cut -f1)"
echo "==> OK : $OUT ($SIZE, cible $TARGET)"
echo "Tu peux maintenant lancer : npm run app:build"
