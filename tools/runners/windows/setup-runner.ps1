# One-off: download and register the camstead-windows runner (token on stdin). No admin, no service.
param([string]$Version = "2.338.2")
$ErrorActionPreference = 'Stop'
$token = [Console]::In.ReadLine()
$R = Join-Path $env:USERPROFILE 'camstead-runner'
New-Item -ItemType Directory -Force -Path $R | Out-Null
Set-Location $R
if (-not (Test-Path "$R\config.cmd")) {
  $zip = Join-Path $env:TEMP 'actions-runner-win-x64.zip'
  Invoke-WebRequest -UseBasicParsing -Uri "https://github.com/actions/runner/releases/download/v$Version/actions-runner-win-x64-$Version.zip" -OutFile $zip
  Expand-Archive -Path $zip -DestinationPath $R -Force
  Remove-Item $zip
}
& "$R\config.cmd" --unattended --url https://github.com/Lightning-Studio-Soft/camstead --token $token --name camstead-windows-pc --labels camstead-windows --work _work --replace 2>&1 | Select-String -Pattern 'added|Saved|error|fail'
# The runner's environment: tools' caches inside its work folder, at most 8 build jobs (the PC is
# the owner's daily machine), and the job-completed cleanup hook.
& (Join-Path $PSScriptRoot 'install-pwsh.ps1')
& (Join-Path $PSScriptRoot 'rust-proxies.ps1')
& (Join-Path $PSScriptRoot 'install-jq.ps1')
Copy-Item -Force (Join-Path $PSScriptRoot 'job-completed.ps1'), (Join-Path $PSScriptRoot 'start-runner.ps1'), (Join-Path $PSScriptRoot 'stop-runner.ps1'), (Join-Path $PSScriptRoot 'runner.cmd') $R -ErrorAction SilentlyContinue
@(
  "ACTIONS_RUNNER_HOOK_JOB_COMPLETED=$R\job-completed.ps1",
  "CARGO_HOME=$R\_work\_cache\cargo",
  "RUSTUP_HOME=$R\_work\_cache\rustup",
  "CARGO_BUILD_JOBS=8",
  "CMAKE_BUILD_PARALLEL_LEVEL=8",
  # CMake 4.1 doesn't know Visual Studio 2026 ("Visual Studio 18 2026"), which the cmake crate
  # picks when it's installed: build C code (opus) with 2022's generator, also installed.
  "CMAKE_GENERATOR=Visual Studio 17 2022",
  "PUB_CACHE=$R\_work\_cache\pub",
  "GRADLE_USER_HOME=$R\_work\_cache\gradle",
  "npm_config_cache=$R\_work\_cache\npm"
) | Set-Content -Path "$R\.env"
"configured; start it with start-runner.ps1"
