#!/usr/bin/env bash
# Télécharge les runtimes Python autonomes et installe les bibliothèques Office.
# Usage : ./scripts/fetch-python-runtime.sh [macos]   (macos : sans celui de Windows)
set -eu

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TAG="20261201"
VERSION="3.12.16"
BASE="https://github.com/astral-sh/python-build-standalone/releases/download/${TAG}"
case "$(uname -m)" in x86_64) MAC_ARCH=x86_64 ;; *) MAC_ARCH=aarch64 ;; esac
MAC_ARCHIVE="cpython-${VERSION}+${TAG}-${MAC_ARCH}-apple-darwin-install_only.tar.gz"
WIN_ARCHIVE="cpython-${VERSION}+${TAG}-x86_64-pc-windows-msvc-install_only.tar.gz"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

fetch_mac() {
  [ -x "$ROOT/vendor/python/macos/python/bin/python3" ] && return
  echo "==> Python ${VERSION} macOS (${MAC_ARCHIVE})"
  mkdir -p "$ROOT/vendor/python/macos"
  curl -fL --retry 3 -o "$TMP/macos.tar.gz" "$BASE/${MAC_ARCHIVE//+/%2B}"
  tar -xzf "$TMP/macos.tar.gz" -C "$ROOT/vendor/python/macos"
}

fetch_windows() {
  [ -f "$ROOT/vendor/python/windows/python/python.exe" ] && return
  echo "==> Python ${VERSION} Windows (${WIN_ARCHIVE})"
  mkdir -p "$ROOT/vendor/python/windows"
  curl -fL --retry 3 -o "$TMP/windows.tar.gz" "$BASE/${WIN_ARCHIVE//+/%2B}"
  tar -xzf "$TMP/windows.tar.gz" -C "$ROOT/vendor/python/windows"
}

fetch_mac
[ "${1:-}" = macos ] || fetch_windows

MAC_PY="$ROOT/vendor/python/macos/python/bin/python3"
WIN_SITE="$ROOT/vendor/python/windows/python/Lib/site-packages"

if ! "$MAC_PY" -c "import docx, openpyxl, pptx, PIL, fitz, mammoth" >/dev/null 2>&1; then
  echo "==> Bibliothèques macOS"
  "$MAC_PY" -m pip install --no-cache-dir \
    python-docx openpyxl python-pptx Pillow 'PyMuPDF==1.24.14' mammoth
fi
touch "$ROOT/vendor/python/macos/python/AGION_PYTHON_READY"
[ "${1:-}" != macos ] || exit 0

if [ ! -d "$WIN_SITE/docx" ] || [ ! -d "$WIN_SITE/fitz" ]; then
  echo "==> Bibliothèques Windows (wheels win_amd64)"
  "$MAC_PY" -m pip install --no-cache-dir --target "$WIN_SITE" \
    --platform win_amd64 --python-version 3.12 --only-binary=:all: \
    python-docx openpyxl python-pptx Pillow 'PyMuPDF==1.24.14' mammoth
fi

touch "$ROOT/vendor/python/windows/python/AGION_PYTHON_READY"
echo "==> Runtimes Python prêts"
