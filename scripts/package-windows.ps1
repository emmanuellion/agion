# Builds a self-contained Windows distribution zip:
#   - NSIS installer
#   - Olala GGUF
#   - LISEZMOI.txt
#
# Run this on Windows after `npm run app:build`:
#   .\scripts\package-windows.ps1 -Installer <setup.exe> -Model <model.gguf>

param(
    [Parameter(Mandatory = $true)][string]$Installer,
    [Parameter(Mandatory = $true)][string]$Model
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Version = (Get-Content (Join-Path $Root "src-tauri\tauri.conf.json") -Raw | ConvertFrom-Json).version
$StageName = "Agion-$Version-Windows-x64"
$Stage = Join-Path $Root "release\$StageName"
$Zip = Join-Path $Root "release\$StageName.zip"

if (-not (Test-Path $Installer)) { throw "Installateur introuvable : $Installer" }
if (-not (Test-Path $Model)) { throw "Modèle introuvable : $Model" }
if ((Get-Item $Model).Length -lt 1GB) {
    throw "Le modèle semble incomplet (moins de 1 Go). Utilise un GGUF q5_k_m complet."
}

New-Item -ItemType Directory -Force -Path (Join-Path $Stage "models") | Out-Null
Copy-Item $Installer (Join-Path $Stage (Split-Path $Installer -Leaf)) -Force
Copy-Item $Model (Join-Path $Stage "models\$(Split-Path $Model -Leaf)") -Force

$Readme = @'
AGION - Distribution Windows x64

1. Extraire ce dossier dans Téléchargements, le Bureau ou Documents.
   Garde le dossier (et le fichier .gguf) jusqu'au premier lancement.
2. Executer Agion_*_x64-setup.exe.
   SmartScreen : Informations complementaires > Executer quand meme
   (l'installateur n'est pas signe).
3. Lancer Agion. Au premier demarrage, l'app detecte le modele dans models\,
   l'importe et demarre le serveur. Le premier demarrage peut prendre 10 a 60 s.
4. Une fois le modele importe, tu peux supprimer ce dossier.

Si le modele n'est pas detecte : Reglages > Modele & serveur > Parcourir.

Configuration incluse : Olala 7A1B q5_k_m, CPU, ~5,7 Go.
Windows 10/11 x64, 8 Go de RAM minimum.
Avec 8 Go, le mode faible RAM est active automatiquement (SSD recommande).
Avec 16 Go, chargement normal.

Aucune donnee ne quitte l'ordinateur.

IMPORTANT : les poids Olala sont prives. Ne redistribue ce zip que si tu disposes
du droit de partager ces poids avec les destinataires.
'@
Set-Content -Path (Join-Path $Stage "LISEZMOI.txt") -Value $Readme -Encoding UTF8

if (Test-Path $Zip) { Remove-Item $Zip -Force }

# bsdtar (inclus dans Windows 10+) gère les archives zip64 > 4 Go.
& tar.exe -a -c -f $Zip -C (Join-Path $Root "release") $StageName
if ($LASTEXITCODE -ne 0) {
    throw "tar.exe a échoué. Compresse le dossier $Stage manuellement en .zip (7-Zip ou l'Explorateur)."
}

$Hash = (Get-FileHash $Zip -Algorithm SHA256).Hash
Set-Content -Path "$Zip.sha256" -Value "$Hash  $StageName.zip" -Encoding ASCII
Write-Host "OK : $Zip" -ForegroundColor Green
Write-Host "Envoie ce zip. Le destinataire l'extrait dans Téléchargements puis suit LISEZMOI.txt."
