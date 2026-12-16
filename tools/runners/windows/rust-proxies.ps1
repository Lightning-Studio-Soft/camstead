# rustup's proxies (cargo.exe, rustc.exe, …) as plain copies of rustup.exe in the runner's own
# CARGO_HOME\bin, which runner.cmd puts ahead of the user's: the user's are symbolic links, which
# Git Bash can't run ("Permission denied"). Toolchains go to the runner's RUSTUP_HOME.
$ErrorActionPreference = 'Stop'
$R = Join-Path $env:USERPROFILE 'camstead-runner'
$bin = "$R\_work\_cache\cargo\bin"
New-Item -ItemType Directory -Force $bin | Out-Null
$rustup = (Get-Command rustup.exe).Source
foreach ($n in 'rustup', 'cargo', 'rustc', 'rustdoc', 'rustfmt', 'cargo-fmt', 'cargo-clippy', 'clippy-driver') {
  Copy-Item -Force $rustup "$bin\$n.exe"
}
"rustup proxies in $bin"
