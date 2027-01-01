#!/bin/sh
# Removes Agion from a Mac. Everything goes to the Trash, nothing is erased.
#
#   sh scripts/uninstall-macos.sh           the app only; conversations and settings stay
#   sh scripts/uninstall-macos.sh --tout    with everything Agion keeps
#   --oui        does not ask
#   --app PATH   default: /Applications/Agion.app
#
# The « Stockage » page runs this same file, with --fenetre fr|en (says the
# result in a dialog) and --attendre PID (waits for the app to be closed).
set -u

ID=com.agion.app
APP=/Applications/Agion.app
ALL=0 YES=0 WAIT="" WINDOW=""
while [ $# -gt 0 ]; do
  case "$1" in
    --tout) ALL=1 ;;
    --oui) YES=1 ;;
    --app | --attendre | --fenetre)
      [ $# -ge 2 ] || { echo "Il manque une valeur après $1" >&2; exit 2; }
      case "$1" in --app) APP="$2" ;; --attendre) WAIT="$2" ;; *) WINDOW="$2" ;; esac
      shift ;;
    *) echo "Option inconnue : $1" >&2; exit 2 ;;
  esac
  shift
done

# say <french> <english>
say() {
  text="$1"
  [ "$WINDOW" = en ] && text="$2"
  echo "$text"
  [ -z "$WINDOW" ] || osascript -e 'on run argv' \
    -e 'display dialog (item 1 of argv) with title "Agion" buttons {"OK"} default button 1' \
    -e 'end run' "$text" > /dev/null 2>&1
}
fail() { say "$1" "$2"; exit 1; }

[ -n "${HOME:-}" ] && [ -d "$HOME" ] || fail "Dossier personnel introuvable." "Home folder not found."

running() { ps -axo comm= | grep -Fxq "$APP/Contents/MacOS/agion"; }

# Never another app than Agion, whatever the path given.
if [ -d "$APP" ]; then
  found="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$APP/Contents/Info.plist" 2> /dev/null)"
  [ "$found" = "$ID" ] || fail "$APP n'est pas Agion : rien n'a été supprimé." "$APP is not Agion: nothing was removed."
fi

if [ -n "$WAIT" ]; then
  tries=0
  while kill -0 "$WAIT" 2> /dev/null && [ $tries -lt 120 ]; do
    sleep 0.5
    tries=$((tries + 1))
  done
fi
if running; then
  fail "Agion est encore ouvert : rien n'a été supprimé. Quitte-le (Cmd+Q), puis recommence." \
    "Agion is still open: nothing was removed. Quit it (Cmd+Q), then try again."
fi

LIBRARY="$HOME/Library"
# The app goes last: if something fails before, it can still be opened.
set -- "$LIBRARY/LaunchAgents/Agion.plist" "$LIBRARY/Caches/$ID"
if [ $ALL = 1 ]; then
  set -- "$@" "$LIBRARY/Application Support/$ID" "$LIBRARY/WebKit/$ID" "$LIBRARY/HTTPStorages/$ID" \
    "$LIBRARY/Saved Application State/$ID.savedState" "$LIBRARY/Preferences/$ID.plist"
fi
set -- "$@" "$APP"

echo "À mettre à la Corbeille :"
count=0
for path in "$@"; do
  [ -e "$path" ] || continue
  count=$((count + 1))
  echo "  $(du -sh "$path" 2> /dev/null | cut -f1)  $path"
done
[ $count -gt 0 ] || { say "Agion n'est pas installé sur ce Mac." "Agion is not installed on this Mac."; exit 0; }
if [ $ALL = 0 ]; then
  echo "Tes conversations, réglages et models restent. Pour tout enlever : --tout"
fi
if [ $YES = 0 ]; then
  printf "Continuer ? [o/N] "
  read -r answer || answer=""
  case "$answer" in o | O | oui | Oui) ;; *) echo "Rien n'a été supprimé."; exit 0 ;; esac
fi

# /usr/bin/trash comes with macOS 15. AGION_TRASH is for the tests.
TRASH="${AGION_TRASH:-/usr/bin/trash}"
discard() {
  if [ -x "$TRASH" ]; then
    "$TRASH" "$1"
  else
    # Several have the same name: each gets a folder of its own.
    mkdir -p "$HOME/.Trash" && bin="$(mktemp -d "$HOME/.Trash/Agion-XXXXXX")" && mv "$1" "$bin/"
  fi
}
for path in "$@"; do
  [ -e "$path" ] || continue
  discard "$path" && [ ! -e "$path" ] || fail "Impossible de mettre à la Corbeille : $path. La désinstallation s'est arrêtée là." \
    "Could not move to the Trash: $path. The uninstall stopped there."
done

if [ $ALL = 1 ]; then
  # The microphone, screen and folder permissions given to Agion.
  [ -n "${AGION_TRASH:-}" ] || tccutil reset All "$ID" > /dev/null 2>&1
  say "Agion est désinstallé. Tout est dans la Corbeille : vide-la pour libérer la place et effacer tes API keys." \
    "Agion is uninstalled. Everything is in the Trash: empty it to free the space and erase your API keys."
else
  say "Agion est désinstallé. Tes conversations et tes réglages sont gardés pour une prochaine installation." \
    "Agion is uninstalled. Your conversations and settings are kept for a next install."
fi
