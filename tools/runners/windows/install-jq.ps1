# jq for the runner's jobs (the desktop installer's build reads JSON with it), as a checked copy
# of jqlang's release in the runner's own bin folder, which runner.cmd puts on PATH. No admin.
param([string]$Version = "1.8.2")
$ErrorActionPreference = 'Stop'
$R = Join-Path $env:USERPROFILE 'camstead-runner'
$bin = Join-Path $R 'bin'
New-Item -ItemType Directory -Force $bin | Out-Null
$base = "https://github.com/jqlang/jq/releases/download/jq-$Version"
$exe = Join-Path $bin 'jq.exe'
$tmp = Join-Path $env:TEMP 'jq-windows-amd64.exe'
Invoke-WebRequest -UseBasicParsing -Uri "$base/jq-windows-amd64.exe" -OutFile $tmp
$sumFile = Join-Path $env:TEMP "jq-sha256sum.txt"
Invoke-WebRequest -UseBasicParsing -Uri "$base/sha256sum.txt" -OutFile $sumFile
$sums = Get-Content -Raw $sumFile
Remove-Item $sumFile
$want = ($sums -split "`n" | Where-Object { $_ -match 'jq-windows-amd64\.exe' } | Select-Object -First 1).Split(' ')[0].Trim()
$got = (Get-FileHash -Algorithm SHA256 $tmp).Hash.ToLower()
if (-not $want -or $want -ne $got) { Remove-Item $tmp; throw "jq checksum mismatch (want '$want', got '$got')" }
Move-Item -Force $tmp $exe
& $exe --version
