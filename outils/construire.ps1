# Typage : construit l'application SANS internet, à partir de la réserve locale (.deps).
# Utilisation (dans PowerShell, depuis le dossier du projet) :
#   .\outils\construire.ps1          version de tous les jours : rapide à reconstruire après un changement
#   .\outils\construire.ps1 -Final   version finale, la plus optimisée (bien plus longue à construire)
# Résultat : dist\Typage.exe (et dist\models pour la reconnaissance de texte)
param([switch]$Final)
# 'Continue' : cargo écrit ses messages sur stderr, que PowerShell 5.1 prendrait pour une erreur.
$ErrorActionPreference = 'Continue'
$racine = Split-Path -Parent $PSScriptRoot
$reserve = Join-Path $racine '.deps\cargo'
if (-not (Test-Path $reserve)) {
    Write-Host "Réserve absente ($reserve). Lancez d'abord .\outils\preparer-reserve.ps1 (une seule fois, avec internet)." -ForegroundColor Red
    exit 1
}
$env:CARGO_HOME = $reserve
$env:CARGO_NET_OFFLINE = 'true'
$profil = if ($Final) { 'release' } else { 'rapide' }
Push-Location $racine
try {
    $exe = Join-Path $racine "target\$profil\pdfcraft.exe"
    $cible = Join-Path $racine 'dist\Typage.exe'
    if (Get-Process Typage -ErrorAction SilentlyContinue) {
        Write-Host "Typage est ouvert : fermez-le avant la fin, sinon le nouveau programme ne pourra pas le remplacer." -ForegroundColor Yellow
    }
    cargo build --profile $profil --offline --locked -p pdfcraft
    if ($LASTEXITCODE -ne 0) {
        Write-Host "La construction a échoué (code $LASTEXITCODE)." -ForegroundColor Red
        exit 1
    }
    $dist = Join-Path $racine 'dist'
    New-Item -ItemType Directory -Force $dist | Out-Null
    Copy-Item $exe $cible -Force -ErrorAction Stop
    # Les modèles de reconnaissance de texte (OCR) vont dans dist\models, où l'application les cherche.
    $modeles = Join-Path $racine '.deps\models'
    if (Test-Path $modeles) {
        New-Item -ItemType Directory -Force (Join-Path $dist 'models') | Out-Null
        Copy-Item (Join-Path $modeles '*') (Join-Path $dist 'models') -Force
    } else {
        Write-Host "Attention : pas de modèles OCR dans .deps\models (reconnaissance de texte indisponible)." -ForegroundColor Yellow
    }
    Write-Host "OK : dist\Typage.exe (version $profil)" -ForegroundColor Green
} catch {
    Write-Host "Impossible de remplacer dist\Typage.exe : fermez Typage puis relancez ce script (la compilation est déjà faite, ce sera immédiat)." -ForegroundColor Red
    exit 1
} finally {
    Pop-Location
}
