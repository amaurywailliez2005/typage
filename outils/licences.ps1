# Typage : réunit les licences de toutes les bibliothèques, polices et icônes contenues dans le
# programme, dans dist\LICENCES-TIERCES.txt. L'installateur le pose à côté de Typage : les licences
# MIT, BSD, ISC, Apache… demandent que leur texte accompagne chaque copie.
# Appelé par outils\installateur.ps1.
param([string]$Cible = 'x86_64-pc-windows-msvc')
$ErrorActionPreference = 'Stop'
$racine = Split-Path -Parent $PSScriptRoot
$env:CARGO_HOME = Join-Path $racine '.deps/cargo'
$env:CARGO_NET_OFFLINE = 'true'
Push-Location $racine
try {
    $demande = "cargo metadata --offline --locked --format-version 1 --filter-platform $Cible"
    $json = if ($IsLinux -or $IsMacOS) { sh -c "$demande 2>/dev/null" } else { cmd /c "$demande 2>nul" }
    if ($LASTEXITCODE -ne 0) { throw "cargo metadata a échoué" }
    $m = ($json -join "`n") | ConvertFrom-Json
} finally { Pop-Location }

$paquets = @{}; foreach ($p in $m.packages) { $paquets[$p.id] = $p }
$noeuds = @{}; foreach ($n in $m.resolve.nodes) { $noeuds[$n.id] = $n }
# Ce qui est vraiment dans pdfcraft.exe : les dépendances normales, pas celles des tests.
$vus = @{}
$pile = New-Object System.Collections.Stack
$pile.Push(($m.packages | Where-Object { $_.name -eq 'pdfcraft' }).id)
while ($pile.Count) {
    $id = $pile.Pop()
    if ($vus[$id]) { continue }
    $vus[$id] = $true
    foreach ($d in $noeuds[$id].deps) { if ($d.dep_kinds | Where-Object { $null -eq $_.kind }) { $pile.Push($d.pkg) } }
}

$textes = [ordered]@{}   # texte -> bibliothèques
$sansTexte = @()
function Add-Texte($fichier, $nom) {
    $t = [IO.File]::ReadAllText($fichier).Replace("`r`n", "`n").Trim()
    if (-not $t) { return }
    if (-not $textes.Contains($t)) { $textes[$t] = New-Object System.Collections.Generic.List[string] }
    if (-not $textes[$t].Contains($nom)) { $textes[$t].Add($nom) }
}
$motif = '^(licen[cs]e|copying|copyright|notice|unlicense|ofl)'
foreach ($id in ($vus.Keys | Sort-Object)) {
    $p = $paquets[$id]
    if ($p.name -like 'pdfcraft*') { continue }
    $nom = "$($p.name) $($p.version) ($($p.license))"
    $dossier = Split-Path -Parent $p.manifest_path
    $trouves = @()
    # Une bibliothèque rangée dans un dépôt à plusieurs pièces a sa licence plus haut.
    while ($dossier -and -not $trouves -and $dossier -notmatch '[\\/](checkouts|src|vendor)$' -and $dossier -ne $racine) {
        $trouves = @(Get-ChildItem -LiteralPath $dossier -File | Where-Object { $_.Name -match $motif })
        $sous = Get-ChildItem -LiteralPath $dossier -Directory | Where-Object { $_.Name -match '^licen[cs]es?$' }
        if ($sous) { $trouves += @($sous | Get-ChildItem -File -Recurse) }
        $dossier = Split-Path -Parent $dossier
    }
    if ($trouves) { foreach ($f in $trouves) { Add-Texte $f.FullName $nom } } else { $sansTexte += "$nom  $($p.authors -join ', ')  $($p.repository)" }
}
# Polices, icônes et autres pièces gardées dans le projet.
foreach ($d in 'assets', 'licenses', 'i18n', 'vendor', 'crates') {
    $base = Join-Path $racine $d
    if (-not (Test-Path $base)) { continue }
    Get-ChildItem -LiteralPath $base -File -Recurse | Where-Object { $_.Name -match '^(licen[cs]e|ofl|copying|notice)' -and $_.Extension -in '', '.txt', '.md' -or $_.Name -like '*-LICENSE.txt' } |
        ForEach-Object { Add-Texte $_.FullName $_.FullName.Substring($racine.Length + 1) }
}

$b = New-Object System.Text.StringBuilder
[void]$b.AppendLine("Typage contient les bibliothèques, polices et icônes suivantes. Merci à leurs auteurs.")
[void]$b.AppendLine("Typage contains the following third-party material, under its own licences.")
foreach ($e in $textes.GetEnumerator()) {
    [void]$b.AppendLine("`n" + ('=' * 78))
    foreach ($n in $e.Value) { [void]$b.AppendLine($n) }
    [void]$b.AppendLine(('-' * 78) + "`n" + $e.Key)
}
if ($sansTexte) {
    [void]$b.AppendLine("`n" + ('=' * 78) + "`nPaquets publiés sans fichier de licence ; licence déclarée par leurs auteurs :`n")
    foreach ($n in $sansTexte) { [void]$b.AppendLine($n) }
}
$sortie = Join-Path $racine 'dist/LICENCES-TIERCES.txt'
New-Item -ItemType Directory -Force (Split-Path -Parent $sortie) | Out-Null
[IO.File]::WriteAllText($sortie, $b.ToString(), (New-Object System.Text.UTF8Encoding $true))
Write-Host "OK : dist\LICENCES-TIERCES.txt ($($vus.Count) pièces, $($textes.Count) textes, $($sansTexte.Count) sans fichier)" -ForegroundColor Green
