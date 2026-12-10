# Typage : fabrique l'installateur dist\Typage-Setup.exe à partir de la version finale.
#   .\outils\construire.ps1 -Final      d'abord (plus d'une heure)
#   .\outils\installateur.ps1           ensuite (quelques minutes)
# C'est le fichier à donner à quelqu'un, et celui que la mise à jour automatique télécharge.
$ErrorActionPreference = 'Continue'
$racine = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $racine 'target\release\pdfcraft.exe'
$version = [regex]::Match([IO.File]::ReadAllText((Join-Path $racine 'Cargo.toml')), '(?m)^version = "([^"]+)"').Groups[1].Value
if (-not (Test-Path $exe)) {
    Write-Host "Version finale absente. Lancez d'abord .\outils\construire.ps1 -Final" -ForegroundColor Red
    exit 1
}
$dansExe = (Get-Item $exe).VersionInfo.ProductVersion
if ($dansExe -ne $version) {
    Write-Host "Le programme construit est la version $dansExe, le projet est en $version : relancez .\outils\construire.ps1 -Final" -ForegroundColor Red
    exit 1
}
if (-not (Test-Path (Join-Path $racine '.deps\models\text-detection.onnx'))) {
    Write-Host "Modèles OCR absents : lancez .\outils\preparer-reserve.ps1" -ForegroundColor Red
    exit 1
}
# NSIS (gratuit) : installé normalement, ou la copie que Tauri a déjà téléchargée pour Typhive.
$pistes = @(
    (Get-Command makensis -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source),
    "${env:ProgramFiles(x86)}\NSIS\makensis.exe"
) + @(Get-ChildItem "$env:LOCALAPPDATA\tauri\NSIS*\makensis.exe" -ErrorAction SilentlyContinue | Select-Object -ExpandProperty FullName)
$makensis = $pistes | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $makensis) {
    Write-Host "NSIS est introuvable : installez-le (winget install NSIS.NSIS) puis relancez." -ForegroundColor Red
    exit 1
}
New-Item -ItemType Directory -Force (Join-Path $racine 'dist') | Out-Null
& powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'licences.ps1')
if ($LASTEXITCODE -ne 0) {
    Write-Host "La liste des licences n'a pas pu être faite." -ForegroundColor Red
    exit 1
}
& $makensis /V2 /INPUTCHARSET UTF8 "/DVERSION=$version" (Join-Path $racine 'packaging\windows\typage.nsi')
if ($LASTEXITCODE -ne 0) {
    Write-Host "La fabrication de l'installateur a échoué." -ForegroundColor Red
    exit 1
}
Write-Host "OK : dist\Typage-Setup.exe (Typage $version)" -ForegroundColor Green
