# On the Windows PC (tool/build_native.sh windows copies it and embed-src.tar
# to -Root): the hub library for the desktop app (camstead_embed.dll, x64,
# ADR 0109) into <Root>\bin-embed, and into -AppDir's
# packages\camstead_hub_native\native\windows-x64 when given. The same Rust
# as hub/release/windows.ps1 (<Root>\rustup, the toolchain's own cargo.exe:
# an SSH session can't start rustup's proxies), the MSVC runtime linked
# statically, its own target folder (<Root>\target-embed).
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File build_native_windows.ps1 -Root "$env:USERPROFILE\camstead-hub-release" [-AppDir C:\…\app]
param(
  [Parameter(Mandatory = $true)][string]$Root,
  [string]$AppDir = ""
)
$ErrorActionPreference = "Stop"
$Root = (Resolve-Path $Root).Path
$Toolchain = "1.98.1-x86_64-pc-windows-msvc"
$env:RUSTUP_HOME = "$Root\rustup"
$env:CARGO_HOME = "$Root\cargo"
$env:RUSTUP_AUTO_INSTALL = "0"
$env:CARGO_TARGET_DIR = "$Root\target-embed"
$env:CARGO_INCREMENTAL = "0"
$Tc = "$env:RUSTUP_HOME\toolchains\$Toolchain"
if (-not (Test-Path "$Tc\bin\cargo.exe")) { throw "no Rust $Toolchain in $Root (hub/release/windows.ps1 -InstallRust, owner's OK)" }

$Src = "$Root\embed-src"
if (Test-Path "$Root\embed-src.tar") {
  if (Test-Path $Src) { Remove-Item -Recurse -Force $Src }
  New-Item -ItemType Directory $Src | Out-Null
  tar -xf "$Root\embed-src.tar" -C $Src
  Remove-Item "$Root\embed-src.tar"
}
if (-not (Test-Path "$Src\hub\Cargo.toml")) { throw "no sources in $Src (build_native.sh windows ships them)" }

$env:PATH = "$Tc\bin;$env:PATH"
$env:RUSTC = "$Tc\bin\rustc.exe"
$env:RUSTDOC = "$Tc\bin\rustdoc.exe"
$env:RUSTUP_TOOLCHAIN = $Toolchain
# CMake before 4.2 has no "Visual Studio 18 2026" generator (hub/agent-notes/platforms.md).
if (-not $env:CMAKE_GENERATOR) { $env:CMAKE_GENERATOR = "Visual Studio 17 2022" }
# A fresh Windows needs no Visual C++ Redistributable.
$env:RUSTFLAGS = "-C target-feature=+crt-static"

$Started = Get-Date
Push-Location "$Src\hub"
try {
  & "$Tc\bin\cargo.exe" build --locked --profile embed -p camstead-embed
  if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
} finally { Pop-Location }
Write-Host ("== built in {0:n0} s" -f ((Get-Date) - $Started).TotalSeconds)

New-Item -ItemType Directory -Force "$Root\bin-embed" | Out-Null
$Dll = "$Root\bin-embed\camstead_embed.dll"
Copy-Item -Force "$env:CARGO_TARGET_DIR\embed\camstead_embed.dll" $Dll
if ($AppDir) {
  $Native = "$AppDir\packages\camstead_hub_native\native\windows-x64"
  New-Item -ItemType Directory -Force $Native | Out-Null
  Copy-Item -Force $Dll "$Native\camstead_embed.dll"
  Write-Host "== copied to $Native"
}
Write-Host ("== {0} ({1:n1} MB)" -f $Dll, ((Get-Item $Dll).Length / 1MB))
Write-Host "sha256: $((Get-FileHash -Algorithm SHA256 $Dll).Hash.ToLower())"
