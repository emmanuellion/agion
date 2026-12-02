#!/usr/bin/env bash
# Builds the Windows installer on macOS (Docker, linux/amd64 emulation).
# Usage: ./release/build-windows.sh [path-to-llama.cpp-olala]
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LLAMA_REPO="${1:-${LLAMA_REPO:-$ROOT/../llama.cpp-olala}}"
if [[ ! -f "$LLAMA_REPO/CMakeLists.txt" ]]; then
  for candidate in "$ROOT/../brl/llama.cpp-olala" "$HOME/Documents/git/brl/llama.cpp-olala"; do
    if [[ -f "$candidate/CMakeLists.txt" ]]; then LLAMA_REPO="$candidate"; break; fi
  done
fi
if [[ ! -f "$LLAMA_REPO/CMakeLists.txt" ]]; then
  echo "llama.cpp introuvable ; passe son chemin en argument." >&2
  exit 1
fi

echo "==> Docker image agion-release"
docker build --platform linux/amd64 -t agion-release "$ROOT/release"

echo "==> Build Windows (cargo-xwin, NSIS)"
docker run --rm --platform linux/amd64 \
  -v "$ROOT":/src -w /src \
  -v "$LLAMA_REPO":/llama:ro \
  -v agion-release-cargo:/usr/local/cargo/registry \
  -v agion-release-target:/target \
  -v agion-release-cache:/cache \
  -v agion-release-node:/src/node_modules \
  agion-release sh -euc "sh release/windows.sh"

echo "==> OK : $ROOT/release/Agion-Windows-x64-Setup.exe"
