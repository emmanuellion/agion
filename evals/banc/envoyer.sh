#!/usr/bin/env bash
# Envoie le code d'Agion de cet ordinateur au serveur, tel qu'il est (même non commité), et en fait une version à tester.
# Usage : envoyer.sh VERSION [serveur]. Compte quelques minutes. Rien n'est envoyé aux bancs en cours.
set -euo pipefail
VERSION="${1:?nom de la version, ex. 2027-01-06-relecture}" SERVEUR="${2:-ovh}"
[[ "$VERSION" =~ ^[a-z0-9][a-z0-9.-]{0,40}$ ]] || { echo "Nom refusé : minuscules, chiffres, points et tirets." >&2; exit 1; }
cd "$(dirname "$0")/../.."
DEPUIS="$(git rev-parse --short HEAD) + $(git status --porcelain | wc -l | tr -d ' ') fichiers modifiés"
ssh "$SERVEUR" "test ! -e agion-bench/versions/$VERSION.tar.gz" || { echo "La version $VERSION existe déjà." >&2; exit 1; }
# Comparé par contenu, et daté de l'envoi : sinon cargo garderait l'ancien code d'un fichier modifié avant la dernière compilation.
rsync -rlc --delete --exclude /target --exclude /binaries --exclude /resources --exclude /gen src-tauri/ "$SERVEUR:agion-bench/src/src-tauri/"
ssh "$SERVEUR" "DESCRIPTION='$DEPUIS' bash agion-bench/banc/banc.sh construire $VERSION"
