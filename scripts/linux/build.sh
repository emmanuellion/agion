#!/usr/bin/env bash
# Builds Agion for a server, on Linux: release/agion-serveur-linux-<arch>.tar.gz
# holds the program and its installer (docs/SERVEUR.md).
#
# Needs Node.js, Rust, a C compiler, cmake and libwebkit2gtk-4.1-dev.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."

[ -d node_modules ] || npm ci
npm run build
# Tauri's build script wants this folder; a server makes its own Python environment.
mkdir -p src-tauri/resources/python
cargo build --release --locked --manifest-path src-tauri/Cargo.toml \
  --no-default-features --features server --bin agion-server

arch="$(uname -m)"
llama="src-tauri/binaries/llama-server-$(rustc -vV | sed -n 's/^host: //p')"
[ -x "$llama" ] || ./scripts/build-llama.sh
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir "$work/agion-serveur"
install -m 755 "${CARGO_TARGET_DIR:-src-tauri/target}/release/agion-server" \
  scripts/linux/install.sh "$work/agion-serveur/"
install -m 755 "$llama" "$work/agion-serveur/llama-server"
mkdir -p release
out="release/agion-serveur-linux-$arch.tar.gz"
tar -C "$work" --owner=0 --group=0 -czf "$out" agion-serveur
(cd release && sha256sum "$(basename "$out")" > "$(basename "$out").sha256")
echo "==> $out"
