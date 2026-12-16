# On the Windows PC (ship.sh copies it and the app's sources to -Root): the
# app's Windows release build into <Root>\src\app\build\windows\x64\runner\Release,
# and optionally its tests. Everything it prints also goes to <Root>\out\build.txt.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File build.ps1 [-Root $env:USERPROFILE\camstead-app-release] [-EnvName local] [-Test] [-TestArgs "--exclude-tags demo-assets"] [-NoBuild]
#
# -EnvName  the app's env/<name>.json (dart-defines); when ship.sh sent none,
#           env/<name>.example.json is copied to it (the demo build: local).
# -Test     runs `flutter test` with -TestArgs after the build. Goldens skip
#           themselves off Linux (test/flutter_test_config.dart).
# -NoBuild  only pub get (and the tests).
param(
  [string]$Root = "$env:USERPROFILE\camstead-app-release",
  [string]$EnvName = "local",
  [switch]$Test,
  [string]$TestArgs = "--exclude-tags demo-assets",
  [switch]$NoBuild
)
$ErrorActionPreference = "Stop"
$Root = (Resolve-Path $Root).Path
$App = "$Root\src\app"
$Flutter = "$Root\flutter\bin\flutter.bat"
if (-not (Test-Path $Flutter)) { throw "no Flutter in $Root\flutter (run setup.ps1 first)" }
if (-not (Test-Path "$App\pubspec.yaml")) { throw "no app in $App (ship.sh sends it)" }
$env:PUB_CACHE = "$Root\pub-cache"
$env:FLUTTER_SUPPRESS_ANALYTICS = "true"
$env:PATH = "$Root\flutter\bin;$Root\nasm;C:\Program Files\Git\cmd;$env:PATH"

New-Item -ItemType Directory -Force "$Root\out" | Out-Null
$Log = "$Root\out\build.txt"
$Writer = [System.IO.StreamWriter]::new($Log, $false, [System.Text.UTF8Encoding]::new($false))
function Say([string]$Line) { Write-Host $Line; $Writer.WriteLine($Line); $Writer.Flush() }

# Runs flutter, every line to the console and the log; returns its exit code.
# stderr is read as text (Continue): under Stop, PowerShell 5.1 throws on a
# native command's first stderr line.
function Flutter([string[]]$FlutterArgs) {
  Say "== flutter $($FlutterArgs -join ' ')"
  $Started = Get-Date
  $ErrorActionPreference = "Continue"
  & $Flutter @FlutterArgs 2>&1 | ForEach-Object { Say "$_" }
  $Code = $LASTEXITCODE
  $ErrorActionPreference = "Stop"
  Say ("== exit {0} after {1:n0} s" -f $Code, ((Get-Date) - $Started).TotalSeconds)
  return $Code
}

$Failed = 0
try {
  Push-Location $App
  $Defines = "env\$EnvName.json"
  if (-not (Test-Path $Defines)) {
    if (-not (Test-Path "env\$EnvName.example.json")) { throw "no env\$EnvName.json or env\$EnvName.example.json" }
    Copy-Item "env\$EnvName.example.json" $Defines
    Say "== $Defines from env\$EnvName.example.json"
  }
  if ((Flutter @("--version")) -ne 0) { throw "flutter --version failed" }
  if ((Flutter @("pub", "get")) -ne 0) { throw "pub get failed" }
  if (-not $NoBuild) {
    if ((Flutter @("build", "windows", "--release", "--dart-define-from-file=$Defines")) -ne 0) { $Failed = 1 }
    $Exe = Get-ChildItem "$App\build\windows\x64\runner\Release\*.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($Exe) { Say ("== {0} ({1:n1} MB)" -f $Exe.FullName, ($Exe.Length / 1MB)) } else { Say "== no .exe in build\windows\x64\runner\Release"; $Failed = 1 }
  }
  if ($Test) {
    $Split = @("test") + @($TestArgs -split " " | Where-Object { $_ })
    if ((Flutter $Split) -ne 0) { $Failed = 1 }
  }
} finally {
  Pop-Location
  Say "== done, failed=$Failed"
  $Writer.Close()
}
exit $Failed
