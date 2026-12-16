# On the Windows PC: Flutter 3.47.5 (stable, x64) for the app's Windows
# build, in <Root>\flutter with its pub cache in <Root>\pub-cache (owner's
# OK, 2026-10-26: this folder only, nothing system-wide). Idempotent.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File setup.ps1 [-Root $env:USERPROFILE\camstead-app-release]
#
# It never runs `flutter config` or `--disable-analytics`: both write the
# user's own settings, which the PC's other Flutter installs share
# (Windows desktop is on by default since Flutter 2.10). flutter.cmd sets
# FLUTTER_SUPPRESS_ANALYTICS for each run instead.
param([string]$Root = "$env:USERPROFILE\camstead-app-release")
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue" # Invoke-WebRequest is slow with the bar
$Version = "3.47.5"
# releases_windows.json (storage.googleapis.com/flutter_infra_release), 2026-10-26.
$Url = "https://storage.googleapis.com/flutter_infra_release/releases/stable/windows/flutter_windows_$Version-stable.zip"
$Sha256 = "0ccd71931f49c2fbe394b1eeb6d79af3d624058a043ea0d03d34160581624fb8"

New-Item -ItemType Directory -Force $Root | Out-Null
$Root = (Resolve-Path $Root).Path
$Sdk = "$Root\flutter"
$env:PUB_CACHE = "$Root\pub-cache"
$env:FLUTTER_SUPPRESS_ANALYTICS = "true"
$env:PATH = "$Sdk\bin;$env:PATH"

function Installed {
  $f = "$Sdk\bin\cache\flutter.version.json"
  if (-not (Test-Path $f)) { return $false }
  return ((Get-Content -Raw $f | ConvertFrom-Json).frameworkVersion -eq $Version)
}

if ((Test-Path "$Sdk\bin\flutter.bat") -and (Installed)) {
  Write-Host "== Flutter $Version already in $Sdk"
} else {
  if (Test-Path $Sdk) { Remove-Item -Recurse -Force $Sdk }
  $Zip = "$Root\flutter_windows_$Version-stable.zip"
  if (-not (Test-Path $Zip) -or (Get-FileHash -Algorithm SHA256 $Zip).Hash -ne $Sha256) {
    Write-Host "== Downloading $Url"
    Invoke-WebRequest -UseBasicParsing $Url -OutFile $Zip
  }
  $Got = (Get-FileHash -Algorithm SHA256 $Zip).Hash
  if ($Got -ne $Sha256) { Remove-Item $Zip; throw "sha256 mismatch: $Got" }
  Write-Host "== Extracting into $Root (the zip holds flutter\)"
  # Windows' tar (bsdtar) reads zips, much faster than Expand-Archive.
  tar -xf $Zip -C $Root
  if ($LASTEXITCODE -ne 0) { throw "tar failed ($LASTEXITCODE)" }
  Remove-Item $Zip
}

# NASM for webcrypto's BoringSSL (its Windows build assembles), in
# <Root>\nasm; build.ps1 and flutter.cmd put it on PATH. nasm.us publishes
# no checksum: this is the zip's as downloaded on 2026-10-26.
$NasmVersion = "3.02"
$NasmSha256 = "161d0bfaff53c2f9e9f3e69fd0672323ebabafd1268976a5cec11be92a19aee7"
$Nasm = "$Root\nasm"
if (Test-Path "$Nasm\nasm.exe") {
  Write-Host "== NASM already in $Nasm"
} else {
  $NasmZip = "$Root\nasm-$NasmVersion-win64.zip"
  Invoke-WebRequest -UseBasicParsing "https://www.nasm.us/pub/nasm/releasebuilds/$NasmVersion/win64/nasm-$NasmVersion-win64.zip" -OutFile $NasmZip
  $Got = (Get-FileHash -Algorithm SHA256 $NasmZip).Hash
  if ($Got -ne $NasmSha256) { Remove-Item $NasmZip; throw "NASM sha256 mismatch: $Got" }
  tar -xf $NasmZip -C $Root
  if ($LASTEXITCODE -ne 0) { throw "tar failed ($LASTEXITCODE)" }
  Remove-Item $NasmZip
  Move-Item "$Root\nasm-$NasmVersion" $Nasm
}

Write-Host "== flutter --version"
& "$Sdk\bin\flutter.bat" --version
if ($LASTEXITCODE -ne 0) { throw "flutter --version failed ($LASTEXITCODE)" }
if (-not (Installed)) { throw "$Sdk is not Flutter $Version" }

Write-Host "== flutter precache --windows"
& "$Sdk\bin\flutter.bat" precache --windows
if ($LASTEXITCODE -ne 0) { throw "precache failed ($LASTEXITCODE)" }

Write-Host "== flutter doctor -v"
# Doctor's device check starts adb, which leaves %TEMP%\adb.log.
$AdbLog = "$env:TEMP\adb.log"
$HadAdbLog = Test-Path $AdbLog
& "$Sdk\bin\flutter.bat" doctor -v
if (-not $HadAdbLog -and (Test-Path $AdbLog)) { Remove-Item -Force $AdbLog -ErrorAction SilentlyContinue }
