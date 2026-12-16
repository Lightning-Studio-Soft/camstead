# On the Windows PC (release.sh windows copies it and src.tar to -Root): the
# hub for x86_64 Windows into <Root>\bin\camstead-hub.exe. First built
# 2026-10-25 (README.md here, "Windows").
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File windows.ps1 -Root "$env:USERPROFILE\camstead-hub-release" [-InstallRust] [-SignThumbprint <sha1>] [-DynamicCrt]
#
# -InstallRust   installs Rust 1.98.1 (minimal) into <Root>\rustup and <Root>\cargo
#                only: the PC's own rustup and PATH are left alone. Without it, a
#                missing toolchain stops the script with the steps.
# -SignThumbprint  signs the exe with that code-signing certificate from the
#                current user's store (signtool from the Windows SDK, SHA-256, an
#                RFC 3161 timestamp). Owner only.
# -DynamicCrt    links the MSVC runtime as a DLL (vcruntime140.dll) instead of
#                statically; the default is static, so a fresh Windows needs no
#                Visual C++ Redistributable.
param(
  [Parameter(Mandatory = $true)][string]$Root,
  [switch]$InstallRust,
  [string]$SignThumbprint = "",
  [switch]$DynamicCrt
)
$ErrorActionPreference = "Stop"
$Root = (Resolve-Path $Root).Path
$Toolchain = "1.98.1-x86_64-pc-windows-msvc"
$env:RUSTUP_HOME = "$Root\rustup"
$env:CARGO_HOME = "$Root\cargo"
$env:RUSTUP_AUTO_INSTALL = "0"
$env:CARGO_TARGET_DIR = "$Root\target"
$env:CARGO_INCREMENTAL = "0"
$Tc = "$env:RUSTUP_HOME\toolchains\$Toolchain"

if (Test-Path "$Root\src.tar") {
  if (Test-Path "$Root\src") { Remove-Item -Recurse -Force "$Root\src" }
  New-Item -ItemType Directory "$Root\src" | Out-Null
  tar -xf "$Root\src.tar" -C "$Root\src"
  Remove-Item "$Root\src.tar"
}
if (-not (Test-Path "$Root\src\hub\Cargo.toml")) { throw "no sources in $Root\src (release.sh windows ships them)" }

if (-not (Test-Path "$Tc\bin\cargo.exe")) {
  if (-not $InstallRust) {
    Write-Host "Rust $Toolchain is not in $Root. Install it there (nothing else changes) with:"
    Write-Host "  powershell -NoProfile -ExecutionPolicy Bypass -File $Root\windows.ps1 -Root $Root -InstallRust"
    Write-Host "Also needed: Visual Studio's C++ build tools and CMake (both on this PC on 2026-10-18)."
    exit 3
  }
  Write-Host "== Rust $Toolchain into $Root (rustup-init, minimal)"
  $Init = "$Root\rustup-init.exe"
  Invoke-WebRequest -UseBasicParsing "https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe" -OutFile $Init
  & $Init -y --no-modify-path --profile minimal --default-toolchain $Toolchain
  if ($LASTEXITCODE -ne 0) { throw "rustup-init failed ($LASTEXITCODE)" }
  Remove-Item $Init
}

# The toolchain's own cargo.exe and rustc.exe: an SSH session can't start
# rustup's proxies (docs/qa/2026-10-18-hub-macos-windows, "How it was run on the PC").
$env:PATH = "$Tc\bin;$env:PATH"
$env:RUSTC = "$Tc\bin\rustc.exe"
$env:RUSTDOC = "$Tc\bin\rustdoc.exe"
$env:RUSTUP_TOOLCHAIN = $Toolchain
# CMake before 4.2 has no "Visual Studio 18 2026" generator (hub/agent-notes/platforms.md).
if (-not $env:CMAKE_GENERATOR) { $env:CMAKE_GENERATOR = "Visual Studio 17 2022" }
if (-not $DynamicCrt) { $env:RUSTFLAGS = "-C target-feature=+crt-static" }

Push-Location "$Root\src\hub"
try {
  & "$Tc\bin\cargo.exe" build --release --locked -p camstead-hub
  if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
} finally { Pop-Location }

New-Item -ItemType Directory -Force "$Root\bin" | Out-Null
$Exe = "$Root\bin\camstead-hub.exe"
Copy-Item -Force "$env:CARGO_TARGET_DIR\release\camstead-hub.exe" $Exe

if ($SignThumbprint) {
  $Signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" | Sort-Object FullName | Select-Object -Last 1
  if (-not $Signtool) { throw "signtool.exe not found (Windows SDK)" }
  & $Signtool.FullName sign /sha1 $SignThumbprint /fd sha256 /tr http://timestamp.digicert.com /td sha256 $Exe
  if ($LASTEXITCODE -ne 0) { throw "signtool failed ($LASTEXITCODE)" }
}

& $Exe --help | Select-Object -First 5
Write-Host "signature: $((Get-AuthenticodeSignature $Exe).Status)"
Write-Host "sha256: $((Get-FileHash -Algorithm SHA256 $Exe).Hash.ToLower())  $Exe"
