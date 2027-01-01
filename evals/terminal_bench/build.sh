#!/usr/bin/env bash
# Construit agion.tar.gz sur un Linux x86_64 avec Docker, depuis ce dépôt. Usage : build.sh [dossier du banc]. PAQUET : un autre nom
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
SRC="${SRC:-$(cd "$HERE/../.." && pwd)}"
BENCH="${1:-$HOME/agion-bench}"
mkdir -p "$BENCH/cargo"
# Tauri veut voir ces fichiers pour compiler. agion-eval ne s'en sert pas.
mkdir -p "$SRC/dist" "$SRC/src-tauri/binaries" "$SRC/src-tauri/resources/python"
[ -n "$(ls -A "$SRC/src-tauri/resources/python")" ] || touch "$SRC/src-tauri/resources/python/LISEZMOI"
[ -e "$SRC/src-tauri/binaries/llama-server-x86_64-unknown-linux-gnu" ] || touch "$SRC/src-tauri/binaries/llama-server-x86_64-unknown-linux-gnu"
# Pas l'optimisation du paquet publié : l'agent attend surtout le modèle et les commandes.
docker build -q -t agion-bench-build - < "$HERE/Dockerfile"
docker run --rm --cpus 5 --memory 8g --cpu-shares 256 -v "$SRC:/src" -v "$BENCH/cargo:/usr/local/cargo/registry" -w /src/src-tauri \
  -e CARGO_PROFILE_RELEASE_LTO=off -e CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 -e CARGO_INCREMENTAL=1 \
  agion-bench-build cargo build --release --locked -j5 --bin agion-eval
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$SRC/src-tauri/Cargo.toml" | head -1)"
docker run --rm --cpus 5 -v "$SRC:/src:ro" -v "$HERE/bundle.sh:/bundle.sh:ro" -v "$BENCH:/out" \
  agion-bench-build bash /bundle.sh /src/src-tauri/target/release/agion-eval "$VERSION" "/out/${PAQUET:-agion}.tar.gz"
