<#
  Rilascio Docker di Organizer: il programma dentro un contenitore, aperto dal browser su
  http://localhost:6080. Solo locale: costruisce l'immagine, la prova (prova_docker.ps1) e scrive in
  rilascio\ il file da distribuire. Nessun invio a registri: l'immagine si carica con `docker load`.
    rilascio\Master-Organizer-<v>-docker.tar.gz        immagine (docker save | gzip) con tag organizer:<v> e :latest
    rilascio\Master-Organizer-<v>-docker-compose.yml   compose pronto (127.0.0.1:6080, cartella ./dati)
  Serve il binario Linux del rilascio (rilascia_linux.ps1 lo crea in rilascio\).
  Avvio: powershell -NoProfile -File rust\docker\rilascia_docker.ps1 [-SenzaProve]
#>
param([switch]$SenzaProve)
$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent $PSScriptRoot
$radice = Split-Path -Parent $rust
$out = Join-Path $radice 'rilascio'
$v = (Select-String -LiteralPath (Join-Path $rust 'Cargo.toml') -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
if (-not $v) { throw 'Versione non trovata in rust\Cargo.toml' }
$bin = "Master-Organizer-$v-linux-x86_64"
if (-not (Test-Path -LiteralPath (Join-Path $out $bin))) { throw "manca rilascio\${bin}: prima rilascia_linux.ps1" }
Write-Host "Organizer $v per Docker" -ForegroundColor Cyan

# contesto di build minimo: solo i file che servono, mai tutto il progetto
$ctx = Join-Path ([IO.Path]::GetTempPath()) "organizer_docker_$v"
if (Test-Path -LiteralPath $ctx) { Remove-Item -LiteralPath $ctx -Recurse -Force }
New-Item -ItemType Directory $ctx | Out-Null
foreach ($f in 'Dockerfile', 'avvio.sh', 'openbox-rc.xml') { Copy-Item -LiteralPath (Join-Path $PSScriptRoot $f) $ctx }
Copy-Item -LiteralPath (Join-Path $out $bin) $ctx
try {
    docker build --pull --no-cache -q -t "organizer:$v" -t 'organizer:latest' --build-arg "VERSIONE=$v" $ctx
    if ($LASTEXITCODE -ne 0) { throw 'costruzione dell''immagine fallita' }
} finally { Remove-Item -LiteralPath $ctx -Recurse -Force -ErrorAction SilentlyContinue }

if (-not $SenzaProve) {
    & (Join-Path $PSScriptRoot 'prova_docker.ps1') -Immagine "organizer:$v" -Versione $v
    if ($LASTEXITCODE -ne 0) { throw 'prova del contenitore fallita' }
}

$tar = Join-Path $out "Master-Organizer-$v-docker.tar.gz"
# docker save in un file temporaneo: PowerShell 5.1 rovina i byte nelle pipe
$tmp = Join-Path $out "Master-Organizer-$v-docker.tar"
docker save -o $tmp "organizer:$v" 'organizer:latest'
if ($LASTEXITCODE -ne 0) { throw 'docker save fallito' }
$in = [IO.File]::OpenRead($tmp); $o = [IO.File]::Create($tar)
$gz = New-Object IO.Compression.GZipStream($o, [IO.Compression.CompressionLevel]::Optimal)
$in.CopyTo($gz); $gz.Dispose(); $o.Dispose(); $in.Dispose()
Remove-Item -LiteralPath $tmp -Force
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'docker-compose.yml') (Join-Path $out "Master-Organizer-$v-docker-compose.yml") -Force
foreach ($n in "Master-Organizer-$v-docker.tar.gz", "Master-Organizer-$v-docker-compose.yml") {
    $h = (Get-FileHash -LiteralPath (Join-Path $out $n) -Algorithm SHA256).Hash.ToLower()
    [IO.File]::WriteAllText((Join-Path $out "$n.sha256"), "$h  $n`n")
    '{0,-52} {1,8:N1} MB' -f $n, ((Get-Item -LiteralPath (Join-Path $out $n)).Length / 1MB)
}
