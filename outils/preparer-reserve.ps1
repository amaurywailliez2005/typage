# Typage : remplit la réserve locale (.deps) avec TOUTES les pièces dont la construction a
# besoin, aux versions exactes de Cargo.lock, plus les deux modèles OCR. À lancer une seule fois,
# avec internet ; ensuite outils\construire.ps1 fonctionne sans internet, même si les sites
# d'origine disparaissent. Gardez une copie de .deps\ (2,5 Go) sur un disque externe.
# 'Continue' : cargo écrit ses messages sur stderr, que PowerShell 5.1 prendrait pour une erreur.
$ErrorActionPreference = 'Continue'
$racine = Split-Path -Parent $PSScriptRoot
$env:CARGO_HOME = Join-Path $racine '.deps\cargo'
Push-Location $racine
try {
    cargo fetch --locked
    if ($LASTEXITCODE -ne 0) {
        Write-Host "Le remplissage a échoué (code $LASTEXITCODE)." -ForegroundColor Red
        exit 1
    }
    # Les deux modèles OCR (licence CC-BY-SA-4.0), vérifiés par leur empreinte (ATTRIBUTION.toml).
    $modeles = Join-Path $racine '.deps\models'
    New-Item -ItemType Directory -Force $modeles | Out-Null
    $attendus = @{
        'text-detection.onnx'   = 'a917b23dbd9524b465df7e922641b3ff2981623df4ded5a0234004ef2fee7cfe'
        'text-recognition.onnx' = '86c145c2edb96c8caed5b1ebb8f44d706408922211451c309c625157dd6061c5'
    }
    foreach ($nom in $attendus.Keys) {
        $fichier = Join-Path $modeles $nom
        if (-not (Test-Path $fichier)) {
            Invoke-WebRequest -UseBasicParsing -Uri "https://ocrs-models.s3-accelerate.amazonaws.com/$nom" -OutFile $fichier
        }
        $h = (Get-FileHash $fichier -Algorithm SHA256).Hash.ToLower()
        if ($h -ne $attendus[$nom]) {
            Remove-Item $fichier
            Write-Host "Empreinte incorrecte pour $nom : fichier supprimé." -ForegroundColor Red
            exit 1
        }
    }
    Write-Host "OK : réserve prête dans .deps" -ForegroundColor Green
} finally {
    Pop-Location
}
