#!/bin/sh
# Ad-hoc sign the .app after Tauri has copied its resources, then rebuild a
# clean DMG. Tauri's default linker signature does not seal added resources.
set -eu

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP="$ROOT/src-tauri/target/release/bundle/macos/Agion.app"
DMG="$ROOT/src-tauri/target/release/bundle/dmg/Agion_0.1.0_aarch64.dmg"

[ -d "$APP" ] || { echo "Agion.app introuvable" >&2; exit 1; }
[ "$(uname -s)" = "Darwin" ] || exit 0

codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict "$APP"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/Agion"
cp -R "$APP" "$TMP/Agion/Agion.app"
ln -s /Applications "$TMP/Agion/Applications"
rm -f "$DMG"
hdiutil create -quiet -volname "Agion" -srcfolder "$TMP/Agion" -ov -format UDZO "$DMG"
echo "==> DMG signé : $DMG"
