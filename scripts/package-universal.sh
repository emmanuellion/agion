#!/usr/bin/env bash
# Builds one self-contained zip for macOS + Windows:
#   - Agion macOS DMG
#   - Agion Windows NSIS installer
#   - Olala q5_k_m GGUF (shared by both)
#   - LISEZMOI + SHA256SUMS
#
# Usage:
#   ./scripts/package-universal.sh /path/to/Olala-q5_k_m.gguf
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="$(python3 -c "import json;print(json.load(open('$ROOT/src-tauri/tauri.conf.json'))['version'])")"
MODEL="${1:-}"
DMG="$ROOT/src-tauri/target/release/bundle/dmg/Agion_${VERSION}_aarch64.dmg"
WIN="$ROOT/release/Agion-Windows-x64-Setup.exe"
STAGE_NAME="Agion-${VERSION}-Universal"
STAGE="$ROOT/release/$STAGE_NAME"
ZIP="$ROOT/release/$STAGE_NAME.zip"

if [[ -z "$MODEL" || ! -f "$MODEL" ]]; then
  echo "Usage: $0 /chemin/vers/Olala-q5_k_m.gguf" >&2
  exit 1
fi
for file in "$DMG" "$WIN"; do
  if [[ ! -f "$file" ]]; then
    echo "Fichier manquant : $file" >&2
    echo "Lance npm run app:build et ./release/build-windows.sh d'abord." >&2
    exit 1
  fi
done

mkdir -p "$STAGE/models"
rm -f "$ZIP"
cp "$DMG" "$WIN" "$STAGE/"
rm -f "$STAGE/models/$(basename "$MODEL")"
ln "$MODEL" "$STAGE/models/$(basename "$MODEL")" 2>/dev/null || \
  cp "$MODEL" "$STAGE/models/$(basename "$MODEL")"

cat > "$STAGE/LISEZMOI.txt" <<'LISEZMOI'
AGION : Distribution macOS + Windows

1. Extraire ce dossier dans Téléchargements, le Bureau ou Documents.
   Garde le dossier (surtout models) jusqu'au premier lancement.
2. Installer :
   - macOS Apple Silicon : ouvrir Agion_*.dmg, glisser Agion dans Applications,
     puis clic droit > Ouvrir la première fois (app non signée).
   - Windows 10/11 x64 : exécuter Agion-Windows-x64-Setup.exe
     (SmartScreen : Informations complémentaires > Exécuter quand même,
     l'installateur n'est pas signé).
3. Lancer Agion. Sur Windows, l'app détecte le modèle dans models/. Sur macOS,
   cliquer sur « Choisir un fichier .gguf » et prendre celui de models/.
   L'app l'importe et démarre le serveur. Prévoir 10 à 60 secondes.
4. Une fois le modèle importé, ce dossier peut être supprimé.

Les outils Word/Excel/PowerPoint sont prêts sans installation : le runtime
Python 3.12 et les bibliothèques Office sont inclus dans l'application.

Si le modèle n'est pas détecté : Réglages > Models > Parcourir.

Configuration incluse : Olala 7A1B q5_k_m, CPU, ~5,6 Gio.
- macOS 14+ Apple Silicon, 8 Go minimum (mode faible RAM auto).
- Windows 10/11 x64, 8 Go minimum (mode faible RAM auto avec 8 Go,
  chargement normal avec 16 Go). SSD recommandé.

Aucune donnée ne quitte l'ordinateur. Les clés API éventuelles restent locales.

IMPORTANT : les poids Olala sont privés. Ne redistribue ce zip que si tu disposes
du droit de partager ces poids avec les destinataires.
LISEZMOI

(cd "$ROOT/release" && zip -0 -r -q "$STAGE_NAME.zip" "$STAGE_NAME")
(
  cd "$STAGE"
  {
    shasum -a 256 "Agion_${VERSION}_aarch64.dmg"
    shasum -a 256 "Agion-Windows-x64-Setup.exe"
    shasum -a 256 "models/$(basename "$MODEL")"
  } > SHA256SUMS.txt
)
(cd "$ROOT/release" && zip -q "$STAGE_NAME.zip" "$STAGE_NAME/SHA256SUMS.txt")
shasum -a 256 "$ZIP" > "$ZIP.sha256"

echo "==> OK : $ZIP ($(du -h "$ZIP" | cut -f1))"
