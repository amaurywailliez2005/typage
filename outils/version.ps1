# Typage : change le numéro de version du projet (Cargo.toml et Cargo.lock).
#   .\outils\version.ps1 1.1.0
param([Parameter(Mandatory)][string]$Version)
$ErrorActionPreference = 'Stop'
if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    Write-Host "Numéro invalide : $Version (attendu X.Y.Z, par exemple 1.1.0)" -ForegroundColor Red
    exit 1
}
$racine = Split-Path -Parent $PSScriptRoot
$sansBom = New-Object System.Text.UTF8Encoding $false
$toml = Join-Path $racine 'Cargo.toml'
$lock = Join-Path $racine 'Cargo.lock'
$t = [IO.File]::ReadAllText($toml)
$avant = [regex]::Match($t, '(?m)^version = "([^"]+)"').Groups[1].Value
$v = [regex]::Escape($avant)
# Le projet et ses pièces (path = "crates/…"), jamais les bibliothèques extérieures.
$t = [regex]::Replace($t, "(?m)^version = `"$v`"", "version = `"$Version`"")
$t = [regex]::Replace($t, "(path = `"crates/[^`"]+`", version = )`"$v`"", "`$1`"$Version`"")
[IO.File]::WriteAllText($toml, $t, $sansBom)
# Dans Cargo.lock, une pièce du projet est un paquet sans ligne « source ».
$l = [IO.File]::ReadAllText($lock)
$l = [regex]::Replace($l, "(\[\[package\]\]\r?\nname = `"[^`"]+`"\r?\nversion = )`"$v`"(?!\r?\nsource)", "`$1`"$Version`"")
[IO.File]::WriteAllText($lock, $l, $sansBom)
Write-Host "Version : $avant -> $Version" -ForegroundColor Green
