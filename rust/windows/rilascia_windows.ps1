<#
  Rilascio Windows di Organizer scritto in Rust: un comando, due file in rilascio\.
  1. cargo auditable build --release: l'exe porta dentro l'elenco delle sue librerie, cosi'
     Trivy e Grype vedono le versioni vere quando lo scansionano
  2. rilascio\Master-Organizer-<versione>-portable.exe (file unico), con la sua impronta SHA-256
  3. rilascio\Master-Organizer-<versione>-setup.exe: lo stesso exe chiuso dall'installatore di sempre
     (windows\installatore.iss, Inno Setup in un container sotto Wine: niente da installare sul PC)
  La versione viene da rust\Cargo.toml. Lo script Python windows\crea_installatore.ps1 resta per il
  programma Python e non si tocca.
  Avvio: powershell -NoProfile -File rust\windows\rilascia_windows.ps1   (-Prova: stampa i passi e basta)
#>
param([switch]$Prova)
$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent $PSScriptRoot
$radice = Split-Path -Parent $rust
$out = Join-Path $radice 'rilascio'
$v = (Select-String -LiteralPath (Join-Path $rust 'Cargo.toml') -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
if (-not $v) { throw 'Versione non trovata in rust\Cargo.toml' }

$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if (Test-Path -LiteralPath $cargoBin) { $env:PATH = "$cargoBin;$env:PATH" }
# nome corto apposta: cargo-auditable passa a rustc tutte le librerie sulla riga di comando e Windows
# si ferma a 32767 caratteri (la 0.16.0 con «target-rilascio» li superava)
$env:CARGO_TARGET_DIR = Join-Path $rust 't'
$exe = Join-Path $env:CARGO_TARGET_DIR 'release\organizer.exe'
$unico = Join-Path $out "Master-Organizer-$v-portable.exe"
$cartella = Join-Path $out 'cartella-rust\Organizer'
$setup = "Master-Organizer-$v-setup.exe"
$inno = 'amake/innosetup@sha256:26a5d82c288fb243aacb5919e528fe3a35a11ec510cbcd79131b32d2c28a2d19'

function Scrivi-Impronta([string]$file) {
    $sha = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLower()
    $nome = Split-Path -Leaf $file
    [System.IO.File]::WriteAllText("$file.sha256", "$sha  $nome`n", (New-Object System.Text.ASCIIEncoding))
    '{0}  {1:N1} MB  {2}' -f $nome, ((Get-Item -LiteralPath $file).Length / 1MB), $sha
}

Write-Host "Organizer $v per Windows (Rust)" -ForegroundColor Cyan
if ($Prova) {
    "cargo auditable build --release --locked -p organizer --features portatile   (CARGO_TARGET_DIR=$env:CARGO_TARGET_DIR)"
    "copia $exe -> $unico (+ .sha256)"
    "cargo auditable build --release --locked -p organizer"
    "copia $exe -> $cartella\Organizer.exe"
    "docker run --rm $inno /DV=$v /DSorgente=Z:\work\rilascio\cartella-rust\Organizer /DUscita=Z:\uscita windows/installatore.iss -> $setup (+ .sha256)"
    return
}

New-Item -ItemType Directory -Force -Path $out | Out-Null
# prima il portatile (dati nella cartella «data» accanto all'exe), poi quello dell'installatore
Push-Location -LiteralPath $rust
try {
    cargo auditable build --release --locked -p organizer --features portatile
    if ($LASTEXITCODE -ne 0) { throw "cargo build del portatile fallito (codice $LASTEXITCODE)" }
} finally { Pop-Location }
if (-not (Test-Path -LiteralPath $exe)) { throw "Manca $exe dopo la build" }
Copy-Item -LiteralPath $exe -Destination $unico -Force
Scrivi-Impronta $unico

Push-Location -LiteralPath $rust
try {
    cargo auditable build --release --locked -p organizer
    if ($LASTEXITCODE -ne 0) { throw "cargo build fallito (codice $LASTEXITCODE)" }
} finally { Pop-Location }

# cartella dell'installatore: ripulita a ogni giro, dentro solo l'exe
$base = Split-Path -Parent $cartella
if (Test-Path -LiteralPath $base) { Remove-Item -LiteralPath $base -Recurse -Force }
New-Item -ItemType Directory -Force -Path $cartella | Out-Null
Copy-Item -LiteralPath $exe -Destination (Join-Path $cartella 'Organizer.exe')

docker run --rm -v "${radice}:/work:ro" -v "${out}:/uscita" $inno "/DV=$v" '/DSorgente=Z:\work\rilascio\cartella-rust\Organizer' '/DUscita=Z:\uscita' 'windows/installatore.iss' | Select-Object -Last 3
if ($LASTEXITCODE -ne 0) { throw "Inno Setup fallito (codice $LASTEXITCODE)" }
$fileSetup = Join-Path $out $setup
if (-not (Test-Path -LiteralPath $fileSetup)) { throw "Inno Setup non ha scritto $setup" }
Scrivi-Impronta $fileSetup
Remove-Item -LiteralPath $base -Recurse -Force
