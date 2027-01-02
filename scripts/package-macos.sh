#!/usr/bin/env bash
# Builds a self-contained macOS distribution zip:
#   - Agion DMG
#   - Olala GGUF
#   - LISEZMOI.txt
#   - SHA256SUMS.txt
#
# Usage:
#   ./scripts/package-macos.sh /path/to/Olala-q5_k_m.gguf
#
# The user picks the GGUF on first launch: macOS asks for a permission before an
# app looks in Downloads, Desktop or Documents, so Agion does not search there.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="$(python3 -c "import json;print(json.load(open('$ROOT/src-tauri/tauri.conf.json'))['version'])")"
TARGET="${TARGET:-$(rustc -vV | sed -n 's/^host: //p')}"
MODEL="${1:-}"
DMG="$ROOT/src-tauri/target/release/bundle/dmg/Agion_${VERSION}_aarch64.dmg"
STAGE_NAME="Agion-${VERSION}-macOS-arm64"
STAGE="$ROOT/release/$STAGE_NAME"
ZIP="$ROOT/release/$STAGE_NAME.zip"

if [[ -z "$MODEL" || ! -f "$MODEL" ]]; then
  echo "Usage: $0 /chemin/vers/Olala.gguf" >&2
  echo "Le modèle doit être un GGUF Olala complet (q5_k_m recommandé, ~5,6 Gio)." >&2
  exit 1
fi
if [[ ! -f "$DMG" ]]; then
  echo "DMG introuvable : $DMG" >&2
  echo "Lance d'abord : npm run app:build" >&2
  exit 1
fi
if [[ "$TARGET" != "aarch64-apple-darwin" ]]; then
  echo "Ce script empaquette l'app macOS arm64 ; cible actuelle : $TARGET" >&2
  exit 1
fi

mkdir -p "$ROOT/release" "$STAGE/models"
rm -f "$STAGE.zip"
cp "$DMG" "$STAGE/"
# Hard link the model when possible (instant, no extra disk space), otherwise copy.
rm -f "$STAGE/models/$(basename "$MODEL")"
ln "$MODEL" "$STAGE/models/$(basename "$MODEL")" 2>/dev/null || \
  cp "$MODEL" "$STAGE/models/$(basename "$MODEL")"

cat > "$STAGE/LISEZMOI.txt" <<'EOF'
AGION : Distribution macOS (Apple Silicon)

1. Extraire ce dossier où tu veux.
   Garde-le (surtout le fichier .gguf) jusqu'au premier lancement.
2. Ouvrir Agion_*.dmg, puis glisser Agion dans le dossier Applications.
3. Lancer Agion. La première fois : clic droit sur Agion > Ouvrir
   (l'application n'est pas signée par Apple).
4. Au premier lancement, clique sur « Choisir un fichier .gguf » et prends celui
   du dossier models/. Agion l'importe et démarre le serveur : le premier
   démarrage peut prendre 10 à 30 secondes.
5. Une fois le modèle importé, tu peux supprimer ce dossier : Agion garde
   une copie (lien physique) dans ses données.

Pour le choisir plus tard : Réglages > Models > Parcourir,
puis sélectionne le fichier .gguf.

Configuration incluse : Olala 7A1B q5_k_m, CPU, ~5,6 Gio.
Fonctionne sur macOS 14+ Apple Silicon, 8 Go de RAM minimum
(mode faible RAM activé automatiquement sur les petites configurations).
Mac Intel non supporté.

Aucune donnée ne quitte l'ordinateur. Les clés API éventuelles restent locales.

IMPORTANT : les poids Olala sont privés. Ne redistribue ce zip que si tu disposes
du droit de partager ces poids avec les destinataires.
EOF

echo "==> Création du zip (stockage, sans recompression du modèle)…"
(cd "$ROOT/release" && zip -0 -r -q "$STAGE_NAME.zip" "$STAGE_NAME")

echo "==> Calcul des empreintes…"
(
  cd "$STAGE"
  {
    shasum -a 256 "Agion_${VERSION}_aarch64.dmg"
    shasum -a 256 "models/$(basename "$MODEL")"
  } > SHA256SUMS.txt
)
# Add the checksums to the archive (the model stays stored, not recompressed).
(cd "$ROOT/release" && zip -q "$STAGE_NAME.zip" "$STAGE_NAME/SHA256SUMS.txt")
shasum -a 256 "$ZIP" > "$ZIP.sha256"

SIZE="$(du -h "$ZIP" | cut -f1)"
echo "==> OK : $ZIP ($SIZE)"
echo "Envoie ce zip. Le destinataire l'extrait dans Téléchargements puis suit LISEZMOI.txt."
