#!/usr/bin/env bash
# Install the locked-down agion-sync SFTP account on a Debian/Ubuntu VPS.
# Run as root: installer.sh 'ssh-ed25519 AAAA... nom-de-l-ordinateur'
set -euo pipefail

USER_NAME="agion-sync"
ROOT_DIR="/srv/agion-sync"
SESSIONS_DIR="${ROOT_DIR}/sessions"
KEYS_FILE="/etc/ssh/agion-sync.keys"
DROPIN="/etc/ssh/sshd_config.d/agion-sync.conf"
SSHD_CONFIG="/etc/ssh/sshd_config"
DROPIN_DIR="/etc/ssh/sshd_config.d"

DRY_RUN=0
KEY_ARG=""

msg() { printf '%s\n' "$*"; }
err() { printf 'Erreur : %s\n' "$*" >&2; }
die() { err "$1"; exit 1; }

run() {
  if (( DRY_RUN )); then
    msg "[--montrer] $*"
  else
    "$@"
  fi
}

usage() {
  cat <<'EOF'
Usage : installer.sh 'ssh-ed25519 AAAA... nom-de-l-ordinateur'
        installer.sh --montrer 'ssh-ed25519 AAAA... nom-de-l-ordinateur'

Ajoute (ou met à jour) la clé d'un ordinateur et configure le compte agion-sync.
À lancer en root sur le VPS.
EOF
}

while (( $# )); do
  case "$1" in
    --montrer|--essai) DRY_RUN=1; shift ;;
    -h|--aide) usage; exit 0 ;;
    --) shift; break ;;
    -*) die "option inconnue : $1" ;;
    *)
      [[ -z "$KEY_ARG" ]] || die "une seule clé à la fois ; relancez le script pour un second ordinateur"
      KEY_ARG="$1"
      shift
      ;;
  esac
done

[[ -n "$KEY_ARG" ]] || { usage; exit 1; }

if (( DRY_RUN )); then
  msg "Mode --montrer : rien ne sera écrit, aucune connexion au serveur."
else
  [[ "$(id -u)" == "0" ]] || die "ce script doit être lancé en root"
fi

command -v ssh-keygen >/dev/null 2>&1 || die "ssh-keygen est absent"
(( DRY_RUN )) || command -v sshd >/dev/null 2>&1 || die "sshd est absent"

# Validate exactly one bare ssh-ed25519 line, no options, no comments beyond the device name.
validate_key() {
  local raw="$1" line file fp type comment

  [[ "$raw" != *$'\n'* && "$raw" != *$'\r'* ]] || die "la clé doit tenir sur une seule ligne"
  [[ "$raw" == ssh-ed25519\ * ]] || die "la clé doit commencer par « ssh-ed25519 » (sans options)"

  line="${raw#"ssh-ed25519 "}"
  [[ "$line" == *" "* ]] || die "format attendu : 'ssh-ed25519 AAAA... nom-de-l-ordinateur'"
  type="${line%% *}"
  comment="${line#* }"
  [[ "$type" =~ ^[A-Za-z0-9+/]+=*$ ]] || die "blob de clé invalide"
  [[ -n "$comment" && "$comment" != *" "* && "$comment" != *$'\t'* ]] || \
    die "le nom de l'ordinateur doit être un seul mot, sans espace"

  file="$(mktemp)" || die "impossible de créer un fichier temporaire"
  printf '%s\n' "$raw" > "$file"
  fp="$(ssh-keygen -lf "$file" 2>&1)" || { rm -f "$file"; die "clé refusée par ssh-keygen -l : $fp"; }
  rm -f "$file"
  [[ "${fp%% *}" == "256" ]] || die "clé ed25519 invalide (ssh-keygen -l n'a pas validé 256 bits)"

  printf '%s\n' "$comment"
}

DEVICE="$(validate_key "$KEY_ARG")"
msg "Ordinateur : ${DEVICE}"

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

# Check Include in sshd_config, and that no Allow/Deny list keeps agion-sync out.
check_sshd_config() {
  local effective list

  if (( DRY_RUN )); then
    msg "[--montrer] vérifierait Include, AllowUsers, AllowGroups, DenyUsers et DenyGroups"
    return 0
  fi
  [[ -f "$SSHD_CONFIG" ]] || die "${SSHD_CONFIG} est absent"
  if ! grep -Eiq '^[[:space:]]*Include[[:space:]]+.*sshd_config\.d/\*' "$SSHD_CONFIG"; then
    die "${SSHD_CONFIG} n'inclut pas sshd_config.d/*.conf ; ajoutez « Include /etc/ssh/sshd_config.d/*.conf » en tête du fichier, puis relancez ce script (rien n'a été modifié)."
  fi
  [[ -d "$DROPIN_DIR" ]] || die "${DROPIN_DIR} est absent (rien n'a été modifié)"

  effective="$(sshd -T 2>/dev/null)" || die "sshd -T échoue ; corrigez la configuration SSH avant de continuer"
  # One « allowusers name » line per name.
  for list in allowusers allowgroups; do
    if grep -q "^${list} " <<< "$effective" && ! grep -qx "${list} ${USER_NAME}" <<< "$effective"; then
      die "la configuration SSH limite les connexions (${list}) sans citer ${USER_NAME} : ajoutez ${USER_NAME} à cette ligne, puis relancez ; rien n'a été modifié."
    fi
  done
  for list in denyusers denygroups; do
    if grep -qx "${list} ${USER_NAME}" <<< "$effective"; then
      die "la configuration SSH refuse ${USER_NAME} (${list}) ; rien n'a été modifié."
    fi
  done
}

check_sshd_config

# Build the key file: « restrict ssh-ed25519 KEY DEVICE », one line per device.
build_keys() {
  local existing="" line
  if [[ -f "$KEYS_FILE" ]]; then
    while IFS= read -r line || [[ -n "$line" ]]; do
      [[ -n "$line" ]] || continue
      if [[ "${line##* }" == "$DEVICE" ]]; then
        REPLACED_LINE="$line"
        continue
      fi
      existing+="${line}"$'\n'
    done < "$KEYS_FILE"
  fi
  NEW_LINE="restrict ${KEY_ARG}"
  NEW_KEYS="${existing}${NEW_LINE}"
}

REPLACED_LINE=""
NEW_LINE=""
NEW_KEYS=""
build_keys

if [[ -n "$REPLACED_LINE" && "$REPLACED_LINE" != "$NEW_LINE" ]]; then
  msg "La clé de « ${DEVICE} » est remplacée par la nouvelle."
elif [[ -n "$REPLACED_LINE" ]]; then
  msg "La clé de « ${DEVICE} » est déjà installée, inchangée."
else
  msg "Ajout de la clé de « ${DEVICE} »."
fi

msg "Compte système : ${USER_NAME} (sans mot de passe, sans terminal)"
msg "Dossier racine du chroot : ${ROOT_DIR} (root:root 0755)"
msg "Dossier des sessions : ${SESSIONS_DIR} (${USER_NAME} 0700)"
msg "Fichier de clés : ${KEYS_FILE} (root:root 0644, chaque ligne préfixée par restrict)"
msg "Configuration SSH : ${DROPIN}"

if (( DRY_RUN )); then
  msg "[--montrer] contenu de ${DROPIN} :"
  dropin_text
  msg "[--montrer] validation : sshd -t, puis systemctl reload ssh (ou sshd), jamais restart"
  msg "[--montrer] empreinte de la clé d'hôte ed25519 :"
  ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub 2>/dev/null || msg "(clé d'hôte ed25519 absente sur ce système)"
  exit 0
fi

# Create the system account: locked password '*' (not '!'), nologin shell, no home creation.
if ! id "$USER_NAME" >/dev/null 2>&1; then
  run useradd --system --no-create-home --home-dir "$ROOT_DIR" \
    --shell /usr/sbin/nologin --user-group "$USER_NAME"
fi
run usermod --shell /usr/sbin/nologin --home-dir "$ROOT_DIR" "$USER_NAME"
run usermod -p '*' "$USER_NAME"

run install -d -m 0755 -o root -g root "$ROOT_DIR"
run install -d -m 0700 -o "$USER_NAME" -g "$USER_NAME" "$SESSIONS_DIR"

# Write keys atomically with root:root 0644.
TMP_KEYS="$(mktemp "${KEYS_FILE}.XXXXXX")" || die "impossible d'écrire ${KEYS_FILE}"
printf '%s\n' "$NEW_KEYS" > "$TMP_KEYS"
chmod 0644 "$TMP_KEYS"
chown root:root "$TMP_KEYS"
mv -f "$TMP_KEYS" "$KEYS_FILE"

# Save the previous drop-in, write the new one, validate before reloading.
BACKUP=""
if [[ -e "$DROPIN" ]]; then
  BACKUP="$(mktemp "${DROPIN}.bak.XXXXXX")"
  cp -p "$DROPIN" "$BACKUP"
fi

write_dropin() {
  dropin_text > "$DROPIN"
  chown root:root "$DROPIN"
  chmod 0644 "$DROPIN"
}

restore_dropin() {
  if [[ -n "$BACKUP" ]]; then
    mv -f "$BACKUP" "$DROPIN"
    BACKUP=""
  else
    rm -f "$DROPIN"
  fi
}

cleanup() { [[ -z "$BACKUP" ]] || rm -f "$BACKUP"; }
trap cleanup EXIT

write_dropin

if ! sshd -t; then
  err "la nouvelle configuration SSH est invalide (sshd -t) ; restauration du fichier précédent"
  restore_dropin
  exit 1
fi

if systemctl reload ssh 2>/dev/null || systemctl reload sshd 2>/dev/null; then
  msg "Service SSH rechargé sans interrompre les connexions ouvertes."
else
  err "le rechargement du service SSH a échoué ; restauration du fichier précédent"
  restore_dropin
  systemctl reload ssh 2>/dev/null || systemctl reload sshd 2>/dev/null || true
  exit 1
fi

msg "Configuration installée et validée."
if [[ -f /etc/ssh/ssh_host_ed25519_key.pub ]]; then
  msg "Empreinte de la clé d'hôte ed25519 du serveur :"
  ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub
else
  msg "Aucune clé d'hôte ed25519 trouvée dans /etc/ssh ; vérifiez HostKey dans sshd_config."
fi
