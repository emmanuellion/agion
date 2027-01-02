#!/usr/bin/env bash
# Install the locked-down agion-sync SFTP account on a Debian/Ubuntu server.
# In one line, on the server:
#   curl -fsSL https://raw.githubusercontent.com/emmanuellion/agion/main/scripts/vps/installer.sh | sudo bash
# The key shown by Agion can follow: ... | sudo bash -s -- 'ssh-ed25519 AAAA... computer-name'
# --en speaks English, --montrer (or --dry-run) changes nothing.
set -euo pipefail
export PATH="$PATH:/usr/sbin:/sbin"

USER_NAME="agion-sync"
ROOT_DIR="/srv/agion-sync"
SESSIONS_DIR="${ROOT_DIR}/sessions"
KEYS_FILE="/etc/ssh/agion-sync.keys"
DROPIN="/etc/ssh/sshd_config.d/agion-sync.conf"
SSHD_CONFIG="/etc/ssh/sshd_config"
DROPIN_DIR="/etc/ssh/sshd_config.d"
HOST_KEY="/etc/ssh/ssh_host_ed25519_key.pub"

DRY_RUN=0
ENGLISH=0
KEY_ARG=""
DEVICE=""
NEW_KEYS=""
BACKUP=""

# Every message in both languages: French, then English.
say() { if (( ENGLISH )); then printf '%s\n' "$2"; else printf '%s\n' "$1"; fi; }
err() { if (( ENGLISH )); then printf 'Error: %s\n' "$2" >&2; else printf 'Erreur : %s\n' "$1" >&2; fi; }
die() { err "$1" "$2"; exit 1; }

usage() {
  say "Usage : installer.sh [--en] [--montrer] ['ssh-ed25519 AAAA... nom-de-l-ordinateur']

Ajoute la clé d'un ordinateur et prépare le compte agion-sync, à lancer en root.
Sans clé, le script la demande. --montrer dit ce qui serait fait, sans rien changer." \
"Usage: installer.sh [--en] [--dry-run] ['ssh-ed25519 AAAA... computer-name']

Adds the key of a computer and sets up the agion-sync account. Run it as root.
Without a key, the script asks for it. --dry-run says what would be done and changes nothing."
}

# The script itself may come through stdin: the key is asked on the terminal.
ask_key() {
  # shellcheck disable=SC2188
  if ! ( : < /dev/tty ) 2>/dev/null; then
    usage >&2
    die "aucune clé donnée" "no key given"
  fi
  say "Dans Agion, ouvre Réglages > Serveur et copie la clé publique de cet ordinateur." \
      "In Agion, open Settings > Server and copy the public key of this computer." > /dev/tty
  if (( ENGLISH )); then printf 'Paste it here: ' > /dev/tty; else printf 'Colle-la ici : ' > /dev/tty; fi
  IFS= read -r KEY_ARG < /dev/tty || die "aucune clé donnée" "no key given"
}

# Exactly one bare ssh-ed25519 line: no options, and one word to name the computer.
read_key() {
  local rest blob file fp
  KEY_ARG="${KEY_ARG//$'\r'/}"
  KEY_ARG="${KEY_ARG#"${KEY_ARG%%[![:space:]]*}"}"
  KEY_ARG="${KEY_ARG%"${KEY_ARG##*[![:space:]]}"}"
  [[ "$KEY_ARG" != *$'\n'* ]] || die "la clé doit tenir sur une seule ligne" "the key must fit on one line"
  [[ "$KEY_ARG" == ssh-ed25519\ * ]] || \
    die "la clé doit commencer par « ssh-ed25519 »" "the key must start with \"ssh-ed25519\""
  rest="${KEY_ARG#"ssh-ed25519 "}"
  blob="${rest%% *}"
  DEVICE="${rest#* }"
  [[ "$rest" == *" "* && -n "$DEVICE" && "$DEVICE" != *[[:space:]]* ]] || \
    die "la clé doit finir par le nom de l'ordinateur, en un seul mot" \
        "the key must end with the name of the computer, in one word"
  [[ "$blob" =~ ^[A-Za-z0-9+/]+=*$ ]] || die "clé incomplète ou abîmée" "incomplete or damaged key"

  file="$(mktemp)"
  printf '%s\n' "$KEY_ARG" > "$file"
  fp="$(ssh-keygen -lf "$file" 2>/dev/null)" || fp=""
  rm -f "$file"
  [[ "${fp%% *}" == "256" ]] || die "clé incomplète ou abîmée" "incomplete or damaged key"
}

dropin_text() {
  cat <<'EOF'
# Agion sync: SFTP-only, chrooted account. Do not edit by hand.
Match User agion-sync
    ChrootDirectory /srv/agion-sync
    ForceCommand internal-sftp -u 0077
    AuthorizedKeysFile /etc/ssh/agion-sync.keys
    AuthenticationMethods publickey
    PasswordAuthentication no
    KbdInteractiveAuthentication no
    DisableForwarding yes
    AllowTcpForwarding no
    AllowStreamLocalForwarding no
    X11Forwarding no
    AllowAgentForwarding no
    PermitTunnel no
    PermitTTY no
    PermitUserRC no
    MaxSessions 4
Match all
EOF
}

# sshd must read our file, and no Allow/Deny list may keep agion-sync out.
check_sshd_config() {
  local effective list
  [[ -f "$SSHD_CONFIG" && -d "$DROPIN_DIR" ]] || \
    die "${SSHD_CONFIG} ou ${DROPIN_DIR} est absent ; rien n'a été modifié" \
        "${SSHD_CONFIG} or ${DROPIN_DIR} is missing; nothing was changed"
  grep -Eiq '^[[:space:]]*Include[[:space:]]+.*sshd_config\.d/\*' "$SSHD_CONFIG" || \
    die "ajoute « Include ${DROPIN_DIR}/*.conf » en tête de ${SSHD_CONFIG}, puis relance ; rien n'a été modifié" \
        "add \"Include ${DROPIN_DIR}/*.conf\" at the top of ${SSHD_CONFIG}, then run this again; nothing was changed"

  effective="$(sshd -T 2>/dev/null)" || \
    die "la configuration SSH actuelle a une erreur (sshd -T) ; rien n'a été modifié" \
        "the current SSH configuration has an error (sshd -T); nothing was changed"
  # One « allowusers name » line per name.
  for list in allowusers allowgroups; do
    if grep -q "^${list} " <<< "$effective" && ! grep -qx "${list} ${USER_NAME}" <<< "$effective"; then
      die "SSH limite les connexions (${list}) : ajoute ${USER_NAME} à cette ligne, puis relance ; rien n'a été modifié" \
          "SSH limits who can connect (${list}): add ${USER_NAME} to that line, then run this again; nothing was changed"
    fi
  done
  for list in denyusers denygroups; do
    if grep -qx "${list} ${USER_NAME}" <<< "$effective"; then
      die "SSH refuse ${USER_NAME} (${list}) ; rien n'a été modifié" \
          "SSH denies ${USER_NAME} (${list}); nothing was changed"
    fi
  done
}

# One « restrict KEY DEVICE » line per computer: the same name replaces its key.
build_keys() {
  local line kept=""
  if [[ -f "$KEYS_FILE" ]]; then
    while IFS= read -r line || [[ -n "$line" ]]; do
      [[ -n "$line" && "${line##* }" != "$DEVICE" ]] || continue
      kept+="${line}"$'\n'
    done < "$KEYS_FILE"
  fi
  NEW_KEYS="${kept}restrict ${KEY_ARG}"
}

reload_ssh() { systemctl reload ssh 2>/dev/null || systemctl reload sshd 2>/dev/null; }

restore_dropin() {
  if [[ -n "$BACKUP" ]]; then
    mv -f "$BACKUP" "$DROPIN"
    BACKUP=""
  else
    rm -f "$DROPIN"
  fi
}

cleanup() { [[ -z "$BACKUP" ]] || rm -f "$BACKUP"; }

install_account() {
  local keys
  # Locked password '*' (not '!', which also refuses keys), no shell, no home created.
  if ! id "$USER_NAME" >/dev/null 2>&1; then
    useradd --system --no-create-home --home-dir "$ROOT_DIR" \
      --shell /usr/sbin/nologin --user-group "$USER_NAME"
  fi
  usermod --shell /usr/sbin/nologin --home "$ROOT_DIR" -p '*' "$USER_NAME"

  install -d -m 0755 -o root -g root "$ROOT_DIR"
  install -d -m 0700 -o "$USER_NAME" -g "$USER_NAME" "$SESSIONS_DIR"

  keys="$(mktemp "${KEYS_FILE}.XXXXXX")"
  printf '%s\n' "$NEW_KEYS" > "$keys"
  chmod 0644 "$keys"
  chown root:root "$keys"
  mv -f "$keys" "$KEYS_FILE"
}

# The new configuration is checked before the reload, and the old one comes back if it fails.
install_dropin() {
  trap cleanup EXIT
  if [[ -e "$DROPIN" ]]; then
    BACKUP="$(mktemp "${DROPIN}.bak.XXXXXX")"
    cp -p "$DROPIN" "$BACKUP"
  fi
  dropin_text > "$DROPIN"
  chown root:root "$DROPIN"
  chmod 0644 "$DROPIN"

  if ! sshd -t; then
    restore_dropin
    die "la nouvelle configuration SSH est refusée ; l'ancienne est remise" \
        "the new SSH configuration is refused; the previous one is back"
  fi
  if ! reload_ssh; then
    restore_dropin
    reload_ssh || true
    die "le service SSH ne s'est pas rechargé ; l'ancienne configuration est remise" \
        "the SSH service did not reload; the previous configuration is back"
  fi
}

# What to type in Agion. The address is read here, without asking any outside service.
summary() {
  local address="" port print
  port="$(sshd -T 2>/dev/null | awk '$1 == "port" { print $2; exit }')" || port=""
  if command -v ip >/dev/null 2>&1; then
    address="$(ip -4 route get 1.1.1.1 2>/dev/null | sed -n 's/.* src \([0-9.]*\).*/\1/p' | head -n 1)" || address=""
  fi
  # A private address is not the one reached from outside.
  if [[ -z "$address" || "$address" =~ ^(10\.|127\.|192\.168\.|172\.(1[6-9]|2[0-9]|3[01])\.|100\.(6[4-9]|[7-9][0-9]|1[01][0-9]|12[0-7])\.) ]]; then
    address="$(say "l'adresse avec laquelle tu te connectes à ce serveur" "the address you use to connect to this server")"
  fi
  print="$(ssh-keygen -lf "$HOST_KEY" 2>/dev/null | awk '{ print $2 }')" || print=""

  say "
C'est prêt pour « ${DEVICE} ». Dans Agion, Réglages > Serveur :
  Serveur   : ${address}
  Port      : ${port:-22}
  Empreinte : ${print:-inconnue}
Clique sur « Tester la connexion », vérifie que l'empreinte est la même, puis active la synchronisation.
Pour un autre ordinateur, relance la même ligne avec sa clé." "
Ready for \"${DEVICE}\". In Agion, Settings > Server:
  Server:      ${address}
  Port:        ${port:-22}
  Fingerprint: ${print:-unknown}
Click \"Test the connection\", check that the fingerprint is the same, then turn on syncing.
For another computer, run the same line again with its key."
}

main() {
  local tool
  while (( $# )); do
    case "$1" in
      --en) ENGLISH=1 ;;
      --montrer|--essai|--dry-run) DRY_RUN=1 ;;
      -h|--aide|--help) usage; exit 0 ;;
      -*) die "option inconnue : $1" "unknown option: $1" ;;
      *)
        [[ -z "$KEY_ARG" ]] || die "une seule clé à la fois, entre apostrophes" "one key at a time, between quotes"
        KEY_ARG="$1"
        ;;
    esac
    shift
  done

  if (( ! DRY_RUN )); then
    [[ "$(id -u)" == "0" ]] || die "lance cette commande avec sudo, ou en root" "run this command with sudo, or as root"
    for tool in sshd systemctl useradd; do
      command -v "$tool" >/dev/null 2>&1 || \
        die "il faut un serveur Debian ou Ubuntu avec SSH (${tool} est absent)" \
            "this needs a Debian or Ubuntu server with SSH (${tool} is missing)"
    done
  fi
  command -v ssh-keygen >/dev/null 2>&1 || die "ssh-keygen est absent" "ssh-keygen is missing"

  [[ -n "$KEY_ARG" ]] || ask_key
  read_key

  if (( DRY_RUN )); then
    say "Rien ne sera changé. Voici ce qui serait fait pour « ${DEVICE} » :
- compte ${USER_NAME}, sans mot de passe ni terminal
- dossier ${SESSIONS_DIR}, le seul que ce compte peut modifier
- clé de cet ordinateur dans ${KEYS_FILE}
- configuration SSH vérifiée puis rechargée, sans couper les connexions. ${DROPIN} :" \
"Nothing will be changed. This is what would be done for \"${DEVICE}\":
- account ${USER_NAME}, without password or terminal
- folder ${SESSIONS_DIR}, the only one this account can change
- key of this computer in ${KEYS_FILE}
- SSH configuration checked, then reloaded without cutting connections. ${DROPIN}:"
    dropin_text
    exit 0
  fi

  check_sshd_config
  build_keys
  install_account
  install_dropin
  summary
}

# Last line on purpose: a download cut short runs nothing.
main "$@"
