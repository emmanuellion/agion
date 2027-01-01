#!/usr/bin/env bash
# Installe Agion sur un serveur Debian ou Ubuntu, ou le met à jour.
#
#   sudo ./install.sh                 installe, ou met à jour en gardant tout
#   sudo ./install.sh --navigateur    ajoute Chrome, pour les pages que l'agent ouvre
#   sudo ./install.sh --desinstaller  retire Agion et garde ses données
#
# Agion tourne avec son propre utilisateur, sans droits d'administration, et
# n'écoute que sur 127.0.0.1 : voir docs/SERVEUR.md.
set -euo pipefail

HOME_DIR=/var/lib/agion
APP_DIR=/opt/agion
UNIT=/etc/systemd/system/agion.service
COMMAND=/usr/local/bin/agion
APPARMOR=/etc/apparmor.d/agion-bwrap
PORT=18791

say() { printf '==> %s\n' "$*"; }
fail() { printf 'Erreur : %s\n' "$*" >&2; exit 1; }

[ "$(id -u)" = 0 ] || fail "lance ce script avec sudo."
[ -d /run/systemd/system ] || fail "ce système n'utilise pas systemd."

uninstall() {
  systemctl disable --now agion 2>/dev/null || true
  if [ -f "$APPARMOR" ]; then
    apparmor_parser -R "$APPARMOR" 2>/dev/null || true
  fi
  rm -f "$UNIT" "$COMMAND" "$APPARMOR"
  rm -rf "$APP_DIR"
  systemctl daemon-reload
  say "Agion est retiré. Ses données restent dans $HOME_DIR."
  echo "    Pour les supprimer aussi, sans retour possible : sudo userdel -r agion"
}

browser=
case "${1:-}" in
  "") ;;
  --navigateur) browser=1 ;;
  --desinstaller) uninstall; exit 0 ;;
  *) fail "option inconnue : $1 (--navigateur ou --desinstaller)" ;;
esac

command -v apt-get > /dev/null || fail "il faut Debian 12 ou plus, ou Ubuntu 22.04 ou plus."
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SOURCE="$HERE/agion-server"
[ -f "$SOURCE" ] || fail "agion-server doit être à côté de ce script."

say "Paquets nécessaires"
export DEBIAN_FRONTEND=noninteractive NEEDRESTART_SUSPEND=1
apt-get update -q > /dev/null
apt-get install -y -q --no-install-recommends \
  bubblewrap git python3 python3-venv ca-certificates curl libgtk-3-0 > /dev/null
# For the tasks started by a pull request or a failed run of GitHub Actions.
apt-get install -y -q --no-install-recommends gh > /dev/null 2>&1 ||
  echo "    gh n'est pas disponible ici : les déclencheurs GitHub attendront que tu l'installes."

# Before anything is replaced: a program made for another system stops here.
trial="$(mktemp -d)"
trap 'rm -rf "$trial"' EXIT
install -m 755 "$SOURCE" "$trial/agion-server"
version="$("$trial/agion-server" version)" ||
  fail "ce programme ne tourne pas ici : il est fait pour un autre processeur ($(uname -m)) ou un système plus récent."

if ! id agion > /dev/null 2>&1; then
  say "Utilisateur « agion »"
  useradd --system --user-group --create-home --home-dir "$HOME_DIR" --shell /bin/bash agion
fi
chmod 750 "$HOME_DIR"

say "$version"
install -d -m 755 "$APP_DIR" "$APP_DIR/bin"
# Renamed into place: the running program keeps its own until it starts again.
install -m 755 "$SOURCE" "$APP_DIR/bin/agion-server.new"
mv -f "$APP_DIR/bin/agion-server.new" "$APP_DIR/bin/agion-server"
if [ -f "$HERE/llama-server" ]; then
  install -m 755 "$HERE/llama-server" "$APP_DIR/bin/llama-server.new"
  mv -f "$APP_DIR/bin/llama-server.new" "$APP_DIR/bin/llama-server"
fi
# A copy of its own: the right below goes to Agion alone.
install -m 750 -g agion /usr/bin/bwrap "$APP_DIR/bin/bwrap.new"
mv -f "$APP_DIR/bin/bwrap.new" "$APP_DIR/bin/bwrap"

# Ubuntu 24.04 refuses sandboxes to the programs it does not know.
if [ -e /proc/sys/kernel/apparmor_restrict_unprivileged_userns ]; then
  cat > "$APPARMOR" <<EOF
# Agion : droit de créer un bac à sable, pour sa seule copie de bubblewrap.
abi <abi/4.0>,
include <tunables/global>

profile agion-bwrap $APP_DIR/bin/bwrap flags=(unconfined) {
  userns,
}
EOF
  apparmor_parser -r "$APPARMOR"
fi

install_browser() {
  if [ "$(. /etc/os-release && echo "$ID")" = debian ]; then
    apt-get install -y -q --no-install-recommends chromium > /dev/null
    return
  fi
  # The chromium of Ubuntu is a snap, which a service cannot start.
  local deb
  deb="google-chrome-stable_current_$(dpkg --print-architecture).deb"
  for _ in 1 2 3 4 5; do
    # A cut or stalled download goes on from where it stopped.
    if curl -fsSL -C - --connect-timeout 20 --speed-limit 1000 --speed-time 30 \
      -o "$trial/$deb" "https://dl.google.com/linux/direct/$deb"; then
      chmod 755 "$trial"
      apt-get install -y -q --no-install-recommends "$trial/$deb" > /dev/null
      return
    fi
    sleep 3
  done
  return 1
}

if [ -n "$browser" ]; then
  say "Navigateur"
  install_browser ||
    echo "    Il n'a pas pu être installé. Agion s'installe sans lui : relance ce script pour réessayer."
fi

cat > "$UNIT" <<EOF
[Unit]
Description=Agion
After=network-online.target
Wants=network-online.target
# A server that comes back after a long cut must find it trying still.
StartLimitIntervalSec=0

[Service]
User=agion
WorkingDirectory=$HOME_DIR
Environment=HOME=$HOME_DIR SHELL=/bin/bash LANG=C.UTF-8
Environment=PATH=$HOME_DIR/.local/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
ExecStart=$APP_DIR/bin/agion-server --port $PORT
Restart=always
RestartSec=5
KillMode=mixed
TimeoutStopSec=20
# A command that takes all the memory is stopped alone, not Agion with it.
OOMPolicy=continue
NoNewPrivileges=yes
PrivateTmp=yes
UMask=0077

[Install]
WantedBy=multi-user.target
EOF

cat > "$COMMAND" <<EOF
#!/bin/sh
# Commandes d'Agion, avec son utilisateur : sudo agion adresse
[ "\$(id -u)" = 0 ] || { echo "Lance cette commande avec sudo : sudo agion \$*" >&2; exit 1; }
[ "\$#" -gt 0 ] || set -- aide
cd $HOME_DIR
exec runuser -u agion -- env -u XDG_DATA_HOME HOME=$HOME_DIR $APP_DIR/bin/agion-server "\$@"
EOF
chmod 755 "$COMMAND"

say "Python, pour les documents Word, Excel et PDF"
"$COMMAND" python > /dev/null ||
  echo "    Pas prêt : l'agent réessaiera, ou lance « sudo agion python »."

say "Démarrage"
systemctl daemon-reload
systemctl enable -q agion
systemctl restart agion
ready=
for _ in $(seq 30); do
  if curl -fsS -o /dev/null "http://127.0.0.1:$PORT/" 2> /dev/null; then ready=1; break; fi
  sleep 1
done
[ -n "$ready" ] || fail "Agion ne répond pas. Son journal : sudo journalctl -u agion -n 50"

if ! runuser -u agion -- "$APP_DIR/bin/bwrap" --ro-bind / / --dev /dev --proc /proc \
  --unshare-net --unshare-pid -- true 2> /dev/null; then
  echo
  echo "Attention : ce système refuse le bac à sable. Agion marche, mais les commandes de"
  echo "l'agent ne sont pas isolées : garde les validations."
fi

who="${SUDO_USER:-root}"
host="$(hostname -I 2> /dev/null | cut -d' ' -f1)"
zone="$(timedatectl show -p Timezone --value 2> /dev/null || true)"
cat <<EOF

Agion tourne, et redémarre tout seul avec le serveur.

1. Sur ton ordinateur, ouvre un tunnel et laisse-le ouvert :

     ssh -N -L $PORT:127.0.0.1:$PORT $who@${host:-adresse-du-serveur}

2. Ouvre dans ton navigateur cette adresse, qui contient ta clé d'accès :

     $("$COMMAND" adresse)

   Pour la revoir : sudo agion adresse

Les tâches planifiées suivent l'heure du serveur : $(date +%H:%M) maintenant, « ${zone:-UTC} ».
Pour l'heure de Paris : sudo timedatectl set-timezone Europe/Paris && sudo systemctl restart agion
EOF
