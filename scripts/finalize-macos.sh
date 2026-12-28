#!/bin/sh
# Sign the .app after Tauri has copied its resources, then rebuild a clean DMG.
# Tauri's default linker signature does not seal added resources.
#
# Ad hoc by default. With an Apple Developer ID, macOS opens it without a warning:
#   MACOS_SIGN_IDENTITY  "Developer ID Application: Name (TEAM)", from the keychain
#   MACOS_NOTARY_KEY     path of the App Store Connect key (.p8), with
#   MACOS_NOTARY_KEY_ID, MACOS_NOTARY_ISSUER
# These are not Tauri's own names: it would sign too early, without Python.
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

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

seal() { codesign --force --options runtime --timestamp --sign "$MACOS_SIGN_IDENTITY" "$@"; }

# Apple reads the file, then its ticket is attached: it opens offline too.
notarize() {
  [ -n "${MACOS_NOTARY_KEY:-}" ] || { echo "==> Signé, mais pas notarisé : MACOS_NOTARY_KEY absent" >&2; return 0; }
  sent="$1"
  if [ -d "$1" ]; then
    sent="$TMP/notary.zip"
    ditto -c -k --keepParent "$1" "$sent"
  fi
  xcrun notarytool submit "$sent" --wait --key "$MACOS_NOTARY_KEY" \
    --key-id "$MACOS_NOTARY_KEY_ID" --issuer "$MACOS_NOTARY_ISSUER"
  # Fails when Apple refused the file.
  xcrun stapler staple "$1"
}

if [ -n "${MACOS_SIGN_IDENTITY:-}" ]; then
  # From the inside out: every program and library, then the app that holds them.
  find "$APP/Contents" -type f \( -perm -u+x -o -name '*.dylib' -o -name '*.so' \) > "$TMP/files"
  while IFS= read -r file; do
    case "$(file -b "$file")" in Mach-O*) ;; *) continue ;; esac
    case "$file" in
      */Contents/MacOS/agion) ;;
      */Resources/python/*) seal --entitlements "$ROOT/src-tauri/Python.entitlements" "$file" ;;
      *) seal "$file" ;;
    esac
  done < "$TMP/files"
  seal --entitlements "$ROOT/src-tauri/Agion.entitlements" "$APP"
else
  codesign --force --deep --sign - "$APP"
fi
codesign --verify --deep --strict "$APP"
[ -z "${MACOS_SIGN_IDENTITY:-}" ] || notarize "$APP"

mkdir -p "$TMP/Agion"
cp -R "$APP" "$TMP/Agion/Agion.app"
ln -s /Applications "$TMP/Agion/Applications"
rm -f "$DMG"
hdiutil create -quiet -volname "Agion" -srcfolder "$TMP/Agion" -ov -format UDZO "$DMG"
if [ -n "${MACOS_SIGN_IDENTITY:-}" ]; then
  codesign --force --timestamp --sign "$MACOS_SIGN_IDENTITY" "$DMG"
  notarize "$DMG"
fi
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
