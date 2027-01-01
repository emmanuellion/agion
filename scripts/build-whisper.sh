#!/usr/bin/env bash
# Builds the dictation engine of macOS (src-tauri/worker/whisper_worker.cpp with
# whisper.cpp) and copies it next to the Tauri app as a sidecar binary.
# Windows does not need it: its dictation runs in Python.
#
# Env:
#   WHISPER_REPO  whisper.cpp checkout (default: vendor/whisper.cpp, downloaded)
#   TARGET        Rust target triple (default: rustc host)
#   JOBS          parallel build jobs
set -euo pipefail

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "Ce moteur ne se compile que sur macOS." >&2
  exit 1
fi

# v1.9.6, pinned by commit: a tag can be moved.
COMMIT=96ec4d9823e9d0211944172da35f9f29134af990

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET="${TARGET:-$(rustc -vV | sed -n 's/^host: //p')}"
JOBS="${JOBS:-$(sysctl -n hw.ncpu)}"

if [[ -z "${WHISPER_REPO:-}" ]]; then
  WHISPER_REPO="$ROOT/vendor/whisper.cpp"
  if [[ "$(git -C "$WHISPER_REPO" rev-parse --verify -q HEAD 2>/dev/null)" != "$COMMIT" || ! -d "$WHISPER_REPO/.git" ]]; then
    echo "==> Téléchargement de whisper.cpp dans $WHISPER_REPO"
    [[ -d "$WHISPER_REPO/.git" ]] || git init -q "$WHISPER_REPO"
    git -C "$WHISPER_REPO" fetch -q --depth 1 https://github.com/ggml-org/whisper.cpp "$COMMIT"
    git -C "$WHISPER_REPO" -c advice.detachedHead=false checkout -q "$COMMIT"
  fi
fi

BUILD_DIR="${BUILD_DIR:-$WHISPER_REPO/build-agion}"
OUT_DIR="$ROOT/src-tauri/binaries"
OUT="$OUT_DIR/whisper-worker-$TARGET"
mkdir -p "$OUT_DIR"

# Same minimum as tauri.conf.json, whatever macOS builds it.
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-14.0}"
echo "==> Configuration de whisper.cpp ($WHISPER_REPO)"
# GGML_NATIVE off: the app must run on every chip of the architecture.
METAL=ON
ARCH=arm64
if [[ "$TARGET" == x86_64-* ]]; then METAL=OFF ARCH=x86_64; fi
cmake -S "$ROOT/src-tauri/worker" -B "$BUILD_DIR" \
  -DWHISPER_REPO="$WHISPER_REPO" \
  -DCMAKE_BUILD_TYPE=Release \
  -DBUILD_SHARED_LIBS=OFF \
  -DCMAKE_OSX_ARCHITECTURES="$ARCH" \
  -DGGML_METAL="$METAL" -DGGML_METAL_EMBED_LIBRARY="$METAL" \
  -DGGML_NATIVE=OFF -DGGML_OPENMP=OFF

echo "==> Compilation de whisper-worker ($JOBS jobs)"
cmake --build "$BUILD_DIR" --target whisper-worker -j "$JOBS"

cp "$BUILD_DIR/whisper-worker" "$OUT"
strip -x "$OUT"
codesign --force --sign - "$OUT"

if otool -L "$OUT" | grep -qE '/opt/homebrew|/usr/local/opt'; then
  echo "Erreur : le binaire dépend de bibliothèques Homebrew :" >&2
  otool -L "$OUT" >&2
  exit 1
fi
echo "==> OK : $OUT ($(du -h "$OUT" | cut -f1), cible $TARGET)"
