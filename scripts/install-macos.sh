#!/bin/sh
# Puts Agion in /Applications. The version it replaces goes to the Trash;
# conversations and settings are not touched.
#
#   sh scripts/install-macos.sh                 the app made by npm run app:build
#   sh scripts/install-macos.sh Agion_x.dmg     a downloaded one (.dmg or .app)
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SOURCE="${1:-$ROOT/src-tauri/target/release/bundle/macos/Agion.app}"
FOLDER="${AGION_APPLICATIONS:-/Applications}" # changed by the tests only
APP="$FOLDER/Agion.app"
NEW="$FOLDER/.Agion-installation.app"
MOUNT=""

clean() {
  rm -rf "$NEW"
  [ -z "$MOUNT" ] || { hdiutil detach -quiet "$MOUNT" || true; rmdir "$MOUNT" 2> /dev/null || true; }
}
trap clean EXIT
fail() { echo "$1" >&2; exit 1; }

[ -e "$SOURCE" ] || fail "Introuvable : $SOURCE
Lance d'abord « npm run app:build », ou donne le chemin d'un .dmg."
case "$SOURCE" in
  *.dmg)
    MOUNT="$(mktemp -d)"
    hdiutil attach -quiet -nobrowse -readonly -mountpoint "$MOUNT" "$SOURCE" || fail "Ce .dmg ne s'ouvre pas."
    SOURCE="$MOUNT/Agion.app" ;;
esac
id="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$SOURCE/Contents/Info.plist" 2> /dev/null || true)"
[ "$id" = com.agion.app ] || fail "Ce n'est pas Agion : $SOURCE"

# Copied and checked beside the old one, which only leaves once this one is good.
rm -rf "$NEW"
ditto "$SOURCE" "$NEW"
codesign --verify --deep --strict "$NEW" || fail "La copie est abîmée : rien n'a changé."

OLD=""
if [ -e "$APP" ]; then
  TRASH="${AGION_TRASH:-/usr/bin/trash}"
  OLD="$FOLDER/Agion (ancienne version).app"
  [ ! -e "$OLD" ] || fail "Une ancienne version gêne : $OLD. Supprime-la, puis recommence."
  mv "$APP" "$OLD"
fi
if ! mv "$NEW" "$APP"; then
  [ -z "$OLD" ] || mv "$OLD" "$APP"
  fail "Installation impossible : rien n'a changé."
fi
if [ -n "$OLD" ]; then
  if [ -x "$TRASH" ]; then
    "$TRASH" "$OLD" || echo "L'ancienne version est restée ici : $OLD"
  else
    mkdir -p "$HOME/.Trash"
    mv "$OLD" "$HOME/.Trash/$(date +%Y%m%d-%H%M%S)-Agion.app" || echo "L'ancienne version est restée ici : $OLD"
  fi
fi

version="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$APP/Contents/Info.plist")"
echo "Agion $version est installé dans $APP."
if ps -axo comm= | grep -Fxq "$APP/Contents/MacOS/agion"; then
  echo "Agion est ouvert : quitte-le (Cmd+Q) et relance-le pour passer à cette version."
fi
