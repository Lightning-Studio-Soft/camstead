# On the Windows PC: the one-hub tests (ADR 0109) with the hub release
# folder's Rust, on the sources `app/tool/build_native.sh windows` shipped
# to <Root>\embed-src: hub.lock and the port (camstead-hub's `instance`),
# the standalone binary refusing a second hub (tests\one_hub.rs, and
# tests\shutdown.rs beside it), the hub inside the app refusing one
# (camstead-embed). Output also in <Root>\hub-tests.txt.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File hub_tests.ps1 [-Root $env:USERPROFILE\camstead-hub-release]
param([string]$Root = "$env:USERPROFILE\camstead-hub-release")
$ErrorActionPreference = "Stop"
$Root = (Resolve-Path $Root).Path
$Toolchain = "1.98.1-x86_64-pc-windows-msvc"
$Tc = "$Root\rustup\toolchains\$Toolchain"
$env:RUSTUP_HOME = "$Root\rustup"
$env:CARGO_HOME = "$Root\cargo"
$env:RUSTUP_AUTO_INSTALL = "0"
$env:RUSTUP_TOOLCHAIN = $Toolchain
$env:CARGO_TARGET_DIR = "$Root\target-tests"
$env:CARGO_INCREMENTAL = "0"
$env:PATH = "$Tc\bin;$env:PATH"
$env:RUSTC = "$Tc\bin\rustc.exe"
$env:RUSTDOC = "$Tc\bin\rustdoc.exe"
if (-not $env:CMAKE_GENERATOR) { $env:CMAKE_GENERATOR = "Visual Studio 17 2022" }
$Log = "$Root\hub-tests.txt"
"" | Set-Content $Log
$Failed = 0
Push-Location "$Root\embed-src\hub"
try {
  foreach ($a in @(
      @("test", "-p", "camstead-hub", "--lib", "instance"),
      @("test", "-p", "camstead-hub", "--test", "one_hub", "--test", "shutdown"),
      @("test", "-p", "camstead-embed"))) {
    "== cargo $($a -join ' ')" | Tee-Object -Append $Log
    $ErrorActionPreference = "Continue"
    & "$Tc\bin\cargo.exe" @a 2>&1 | ForEach-Object { "$_" } | Where-Object { $_ -match "^test |test result|error|panicked|FAILED" } | Tee-Object -Append $Log
    if ($LASTEXITCODE -ne 0) { $Failed = 1 }
    $ErrorActionPreference = "Stop"
  }
} finally { Pop-Location }
"== done, failed=$Failed" | Tee-Object -Append $Log
exit $Failed
