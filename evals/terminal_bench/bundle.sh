#!/usr/bin/env bash
# Fait agion.tar.gz : agion-eval, ses bibliothèques, son chargeur et le Python d'Agion.
# Les images des tâches sont presque nues : rien n'est pris chez elles.
# Se lance dans l'image de Dockerfile. Usage : bundle.sh <agion-eval> <version> <sortie.tar.gz>
set -euo pipefail
BINARY="$1" VERSION="$2" OUT="$3"
HOME_DIR=/installed-agent/agion
TAG=20261201 PYTHON=3.12.16   # Comme scripts/fetch-python-runtime.sh.

rm -rf /tmp/agion && mkdir -p /tmp/agion/lib /tmp/agion/resources
cp "$BINARY" /tmp/agion/agion-eval
strip /tmp/agion/agion-eval
echo "$VERSION" > /tmp/agion/version

ldd "$BINARY" | awk '$3 ~ /^\// {print $3}' | sort -u | xargs -I{} cp -L {} /tmp/agion/lib/
# Chargées en cours de route par la glibc, donc absentes de ldd : la résolution des noms.
cp -L /lib/x86_64-linux-gnu/libnss_{dns,files}.so.2 /lib/x86_64-linux-gnu/libresolv.so.2 /tmp/agion/lib/
cp -L /lib64/ld-linux-x86-64.so.2 /tmp/agion/lib/
for lib in /tmp/agion/lib/*; do
  case "$lib" in */ld-linux*|*/libc.so.6) ;; *) patchelf --set-rpath "$HOME_DIR/lib" "$lib" ;; esac
done
# Pas LD_LIBRARY_PATH : les commandes que l'agent lance en hériteraient.
patchelf --set-interpreter "$HOME_DIR/lib/ld-linux-x86-64.so.2" --force-rpath --set-rpath "$HOME_DIR/lib" /tmp/agion/agion-eval

curl -fsSL --retry 3 "https://github.com/astral-sh/python-build-standalone/releases/download/$TAG/cpython-$PYTHON%2B$TAG-x86_64-unknown-linux-gnu-install_only_stripped.tar.gz" | tar xz -C /tmp/agion/resources
/tmp/agion/resources/python/bin/python3 -m pip install -q --no-cache-dir python-docx openpyxl python-pptx Pillow 'PyMuPDF==1.24.14' mammoth
touch /tmp/agion/resources/python/AGION_PYTHON_READY

chown -R root:root /tmp/agion
tar czf "$OUT" -C /tmp agion
echo "PAQUET $(du -h "$OUT" | cut -f1)"
