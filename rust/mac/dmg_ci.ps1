<#
  I .dmg dalla CI di GitHub (workflow «macOS Rust»), senza rilanci a mano.
  Da lanciare SUBITO dopo il push, prima delle altre compilazioni del rilascio: i collaudi che cadono
  solo su Mac si vedono solo li', e cosi' si correggono prima di aver costruito il resto.
  Se GitHub non trova una macchina libera («not acquired by Runner») rilancia da solo i lavori caduti;
  se cade un collaudo si ferma e ne scrive il nome.
  Uso: powershell -NoProfile -File rust\mac\dmg_ci.ps1 [-Ramo main] [-Uscita rilascio] [-Esecuzione <id>]
  (-Esecuzione: segue un'esecuzione gia' partita invece di avviarne una nuova)
#>
param([string]$Ramo = 'main', [string]$Uscita = '', [string]$Esecuzione = '', [int]$Tentativi = 4)
$ErrorActionPreference = 'Stop'
$radice = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
if (-not $Uscita) { $Uscita = Join-Path $radice 'rilascio' }
$repo = 'mawlll/master-organizer'

$gh = (Get-Command gh -ErrorAction SilentlyContinue).Source
if (-not $gh) { $gh = (Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages\GitHub.cli_*\bin\gh.exe" | Select-Object -First 1).FullName }
if (-not $gh) { throw 'manca gh (GitHub CLI)' }

if (-not $Esecuzione) {
    $indirizzo = & $gh workflow run macos-rust.yml -R $repo --ref $Ramo
    if ($LASTEXITCODE -ne 0) { throw 'avvio del workflow fallito' }
    if ("$indirizzo" -notmatch '/runs/(\d+)') { throw "esecuzione non riconosciuta: $indirizzo" }
    $Esecuzione = $Matches[1]
}
Write-Host "esecuzione $Esecuzione"

$senzaRete = 0
for ($giro = 1; ; $giro++) {
    & $gh run watch $Esecuzione -R $repo --exit-status --interval 60 | Out-Null
    if ($LASTEXITCODE -eq 0) { break }
    # la rete e' caduta, non i lavori: l'esecuzione su GitHub va avanti da sola, e si torna a seguirla
    $stato = & $gh run view $Esecuzione -R $repo --json status,jobs | ConvertFrom-Json
    if (-not $stato -or $stato.status -ne 'completed') {
        if (++$senzaRete -gt 60) { throw "non riesco a seguire l'esecuzione $Esecuzione" }
        Start-Sleep -Seconds 60
        $giro--
        continue
    }
    $lavori = $stato.jobs
    $caduti = @($lavori | Where-Object { $_.conclusion -ne 'success' })
    if ($caduti.Count -eq 0) { throw "non riesco a seguire l'esecuzione $Esecuzione" }
    # annullata a mano (lavori con passi gia' eseguiti e poi interrotti): mai rilanciarla, si
    # scaricherebbero i .dmg di un codice vecchio
    if ($caduti | Where-Object { $_.steps | Where-Object { $_.conclusion -eq 'cancelled' } }) { throw "esecuzione $Esecuzione annullata" }
    # macchina mai assegnata = nessun passo eseguito e nessun collaudo caduto
    $senzaMacchina = @($caduti | Where-Object { -not ($_.steps | Where-Object { $_.conclusion -eq 'failure' }) })
    if ($senzaMacchina.Count -ne $caduti.Count) {
        & $gh run view $Esecuzione -R $repo --log-failed | Select-String -Pattern 'panicked at|^.*---- .* stdout|error(\[E\d+\])?:|##\[error\]' | Select-Object -First 15
        throw "build macOS fallita (collaudo o compilazione): correggere, poi rilanciare"
    }
    if ($giro -ge $Tentativi) { throw "GitHub non ha assegnato una macchina macOS in $Tentativi tentativi: riprovare piu' tardi" }
    Write-Host "nessuna macchina libera: rilancio ($giro di $($Tentativi - 1))" -ForegroundColor Yellow
    & $gh run rerun $Esecuzione -R $repo --failed
    if ($LASTEXITCODE -ne 0) { throw 'rilancio fallito' }
    Start-Sleep -Seconds 30
}

$tmp = Join-Path ([IO.Path]::GetTempPath()) "organizer_dmg_$Esecuzione"
if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Recurse -Force }
& $gh run download $Esecuzione -R $repo -D $tmp
if ($LASTEXITCODE -ne 0) { throw 'scarico degli artefatti fallito' }
New-Item -ItemType Directory -Force $Uscita | Out-Null
$file = @(Get-ChildItem -LiteralPath $tmp -Recurse -File -Filter '*.dmg*')
$dmg = @($file | Where-Object { $_.Name -like '*.dmg' })
if ($dmg.Count -ne 2) { throw "attesi due .dmg, trovati $($dmg.Count)" }
# la CI compila quello che c'e' su GitHub: senza il push sarebbe la versione di prima, sopra i file gia' pubblicati
$v = (Select-String -LiteralPath (Join-Path $radice 'rust\Cargo.toml') -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
if ($dmg | Where-Object { $_.Name -notlike "*-$v-macos-*" }) { throw "i .dmg non sono della ${v}: manca il push?" }
foreach ($f in $file) { Copy-Item -LiteralPath $f.FullName -Destination $Uscita -Force }
foreach ($d in $dmg) {
    $atteso = ((Get-Content -LiteralPath (Join-Path $Uscita "$($d.Name).sha256") -Raw) -split '\s+')[0]
    $vero = (Get-FileHash -LiteralPath (Join-Path $Uscita $d.Name) -Algorithm SHA256).Hash
    if ($atteso -ne $vero) { throw "sha256 diverso: $($d.Name)" }
    Write-Host "ok $($d.Name)" -ForegroundColor Green
}
Remove-Item -LiteralPath $tmp -Recurse -Force
