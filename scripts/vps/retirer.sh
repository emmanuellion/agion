#!/usr/bin/env bash
# Remove the agion-sync SFTP access from a Debian/Ubuntu VPS.
# Run as root: retirer.sh [--cle 'nom-de-l-ordinateur'] [--effacer-les-sessions]
set -euo pipefail
export PATH="$PATH:/usr/sbin:/sbin"

USER_NAME="agion-sync"
ROOT_DIR="/srv/agion-sync"
KEYS_FILE="/etc/ssh/agion-sync.keys"
DROPIN="/etc/ssh/sshd_config.d/agion-sync.conf"

DRY_RUN=0
ERASE=0
DEVICE=""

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
Usage : retirer.sh [--cle 'nom-de-l-ordinateur'] [--effacer-les-sessions] [--montrer]

Sans option : supprime l'accès SFTP, le compte agion-sync et ses clés,
mais GARDE /srv/agion-sync et les sessions.
--cle 'nom' : retire uniquement la clé de cet ordinateur.
--effacer-les-sessions : efface /srv/agion-sync après confirmation « EFFACER ».
EOF
}

main() {
  while (( $# )); do
    case "$1" in
      --montrer|--essai) DRY_RUN=1; shift ;;
      --effacer-les-sessions) ERASE=1; shift ;;
      --cle)
        [[ $# -ge 2 ]] || die "--cle attend un nom d'ordinateur"
        [[ -z "$DEVICE" ]] || die "une seule clé à la fois"
        DEVICE="$2"
        shift 2
        ;;
      -h|--aide) usage; exit 0 ;;
      --) shift; break ;;
      -*) die "option inconnue : $1" ;;
      *) die "argument inattendu : $1 (utilise --cle 'nom')" ;;
    esac
  done

  if (( DRY_RUN )); then
    msg "Mode --montrer : rien ne sera écrit, aucune connexion au serveur."
  else
    [[ "$(id -u)" == "0" ]] || die "ce script doit être lancé en root"
  fi

  (( DRY_RUN )) || command -v sshd >/dev/null 2>&1 || die "sshd est absent"

  # Single-key removal: rewrite the key file, keep the account and the drop-in.
  if [[ -n "$DEVICE" ]] && (( ERASE )); then
    die "--cle retire un seul ordinateur : lance --effacer-les-sessions à part"
  fi
  if [[ -n "$DEVICE" ]]; then
    [[ "$DEVICE" != *" "* && -n "$DEVICE" ]] || die "nom d'ordinateur invalide"
    [[ -f "$KEYS_FILE" ]] || die "${KEYS_FILE} est absent"
    NEW_KEYS=""
    FOUND=0
    while IFS= read -r line || [[ -n "$line" ]]; do
      [[ -n "$line" ]] || continue
      if [[ "${line##* }" == "$DEVICE" ]]; then
        FOUND=1
        continue
      fi
      NEW_KEYS+="${line}"$'\n'
    done < "$KEYS_FILE"

    (( FOUND )) || die "aucune clé trouvée pour « ${DEVICE} »"

    if (( DRY_RUN )); then
      msg "[--montrer] retirerait la clé de « ${DEVICE} » de ${KEYS_FILE}"
      msg "[--montrer] ${KEYS_FILE} contiendrait :"
      printf '%s' "$NEW_KEYS"
      exit 0
    fi

    TMP_KEYS="$(mktemp "${KEYS_FILE}.XXXXXX")" || die "impossible d'écrire ${KEYS_FILE}"
    printf '%s' "$NEW_KEYS" > "$TMP_KEYS"
    chmod 0644 "$TMP_KEYS"
    chown root:root "$TMP_KEYS"
    mv -f "$TMP_KEYS" "$KEYS_FILE"
    msg "Clé de « ${DEVICE} » retirée."
    exit 0
  fi

  # Full removal.
  if (( ERASE )); then
    if (( DRY_RUN )); then
      msg "[--montrer] demanderait la confirmation « EFFACER », puis supprimerait ${ROOT_DIR}"
    else
      msg "Attention : --effacer-les-sessions supprime DÉFINITIVEMENT ${ROOT_DIR} et toutes les sessions."
      printf 'Tape EFFACER pour confirmer : '
      # The script itself may come through stdin: the answer is read on the terminal when there is one.
      # shellcheck disable=SC2188
      if ( : < /dev/tty ) 2>/dev/null; then exec < /dev/tty; fi
      IFS= read -r answer || die "confirmation annulée"
      [[ "$answer" == "EFFACER" ]] || die "confirmation incorrecte ; ${ROOT_DIR} est conservé"
    fi
  else
    msg "${ROOT_DIR} et les sessions sont conservés (utilise --effacer-les-sessions pour tout effacer)."
  fi

  msg "Suppression du drop-in : ${DROPIN}"
  msg "Suppression des clés : ${KEYS_FILE}"
  msg "Suppression du compte système : ${USER_NAME}"

  if (( DRY_RUN )); then
    msg "[--montrer] validation : sshd -t, puis systemctl reload ssh (ou sshd), jamais restart"
    exit 0
  fi

  BACKUP_DROPIN=""
  BACKUP_KEYS=""
  if [[ -e "$DROPIN" ]]; then
    BACKUP_DROPIN="$(mktemp "${DROPIN}.bak.XXXXXX")"
    cp -p "$DROPIN" "$BACKUP_DROPIN"
  fi
  if [[ -e "$KEYS_FILE" ]]; then
    BACKUP_KEYS="$(mktemp "${KEYS_FILE}.bak.XXXXXX")"
    cp -p "$KEYS_FILE" "$BACKUP_KEYS"
  fi

  cleanup() {
    [[ -z "$BACKUP_DROPIN" ]] || rm -f "$BACKUP_DROPIN"
    [[ -z "$BACKUP_KEYS" ]] || rm -f "$BACKUP_KEYS"
  }
  trap cleanup EXIT

  rm -f "$DROPIN" "$KEYS_FILE"

  if ! sshd -t; then
    err "sshd -t échoue ; restauration des fichiers précédents"
    [[ -z "$BACKUP_DROPIN" ]] || mv -f "$BACKUP_DROPIN" "$DROPIN"
    [[ -z "$BACKUP_KEYS" ]] || mv -f "$BACKUP_KEYS" "$KEYS_FILE"
    BACKUP_DROPIN=""
    BACKUP_KEYS=""
    exit 1
  fi

  if ! (systemctl reload ssh 2>/dev/null || systemctl reload sshd 2>/dev/null); then
    err "rechargement SSH impossible ; restauration des fichiers précédents"
    [[ -z "$BACKUP_DROPIN" ]] || mv -f "$BACKUP_DROPIN" "$DROPIN"
    [[ -z "$BACKUP_KEYS" ]] || mv -f "$BACKUP_KEYS" "$KEYS_FILE"
    BACKUP_DROPIN=""
    BACKUP_KEYS=""
    exit 1
  fi

  if id "$USER_NAME" >/dev/null 2>&1; then
    run userdel "$USER_NAME"
  fi
  if getent group "$USER_NAME" >/dev/null 2>&1; then
    run groupdel "$USER_NAME"
  fi

  if (( ERASE )); then
    run rm -rf -- "$ROOT_DIR"
    msg "Sessions effacées."
  else
    msg "Sessions conservées dans ${ROOT_DIR}."
  fi

  msg "Accès agion-sync retiré ; les connexions ouvertes n'ont pas été interrompues."
}

# Last line on purpose: a download cut short runs nothing.
main "$@"
