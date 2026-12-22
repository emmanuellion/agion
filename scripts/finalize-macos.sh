#!/bin/sh
# Ad-hoc sign the .app after Tauri has copied its resources, then rebuild a
# clean DMG. Tauri's default linker signature does not seal added resources.
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="$ROOT/src-tauri/target/release/bundle/macos/Agion.app"
# Same name as the DMG Tauri just wrote, so this one replaces it.
VERSION="$(sed -n 's/^ *"version": *"\([^"]*\)".*/\1/p' "$ROOT/src-tauri/tauri.conf.json" | head -1)"
case "$(uname -m)" in arm64 | aarch64) ARCH=aarch64 ;; *) ARCH=x64 ;; esac
DMG="$ROOT/src-tauri/target/release/bundle/dmg/Agion_${VERSION}_${ARCH}.dmg"

[ -n "$VERSION" ] || { echo "version introuvable dans tauri.conf.json" >&2; exit 1; }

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

# The archive Tauri made for the automatic update holds the app as it was
# before the signature above: made again, then signed with the key.
if [ -n "${TAURI_SIGNING_PRIVATE_KEY:-}" ]; then
  MACOS="$(dirname "$APP")"
  ARCHIVE="$MACOS/Agion_${VERSION}_${ARCH}.app.tar.gz"
  rm -f "$MACOS"/*.app.tar.gz "$MACOS"/*.app.tar.gz.sig
  COPYFILE_DISABLE=1 tar -czf "$ARCHIVE" -C "$MACOS" Agion.app
  mkdir "$TMP/check"
  tar -xzf "$ARCHIVE" -C "$TMP/check"
  codesign --verify --deep --strict "$TMP/check/Agion.app"
  node "$ROOT/node_modules/@tauri-apps/cli/tauri.js" signer sign --app-version "$VERSION" \
    --password "${TAURI_SIGNING_PRIVATE_KEY_PASSWORD:-}" "$ARCHIVE"
  echo "==> Mise à jour signée : $ARCHIVE"
fi
