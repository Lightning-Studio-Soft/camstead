# On the Windows PC (ship.sh copies it and the sources to <Root>\src-hub):
# the app's Windows release build with the hub inside (ADR 0109) into
# <Root>\src-hub\app\build\windows\x64\runner\Release, a check that the hub
# library sits beside camstead.exe, and optionally `flutter test`. Every
# line also goes to <Root>\out\build-hub.txt. The same Flutter, NASM and
# pub cache as the desktop clients' build.ps1 (setup.ps1).
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File build_hub.ps1 [-Root $env:USERPROFILE\camstead-app-release] [-Test] [-TestArgs "…"]
param(
  [string]$Root = "$env:USERPROFILE\camstead-app-release",
  [switch]$Test,
  [string]$TestArgs = "--exclude-tags demo-assets"
)
$ErrorActionPreference = "Stop"
$Root = (Resolve-Path $Root).Path
$App = "$Root\src-hub\app"
$Flutter = "$Root\flutter\bin\flutter.bat"
if (-not (Test-Path $Flutter)) { throw "no Flutter in $Root\flutter (setup.ps1 first)" }
if (-not (Test-Path "$App\pubspec.yaml")) { throw "no app in $App (ship.sh sends it)" }
$env:PUB_CACHE = "$Root\pub-cache"
$env:FLUTTER_SUPPRESS_ANALYTICS = "true"
$env:PATH = "$Root\flutter\bin;$Root\nasm;C:\Program Files\Git\cmd;$env:PATH"

New-Item -ItemType Directory -Force "$Root\out" | Out-Null
$Writer = [System.IO.StreamWriter]::new("$Root\out\build-hub.txt", $false, [System.Text.UTF8Encoding]::new($false))
function Say([string]$Line) { Write-Host $Line; $Writer.WriteLine($Line); $Writer.Flush() }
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
  if (-not (Test-Path "env\local.json")) { Copy-Item "env\local.example.json" "env\local.json" }
  if ((Flutter @("pub", "get")) -ne 0) { throw "pub get failed" }
  if ((Flutter @("build", "windows", "--release", "--dart-define-from-file=env\local.json")) -ne 0) { $Failed = 1 }
  $Out = "$App\build\windows\x64\runner\Release"
  foreach ($f in @("camstead.exe", "camstead_embed.dll")) {
    $Item = Get-ChildItem -Recurse $Out -Filter $f -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($Item) { Say ("== {0} ({1:n1} MB)" -f $Item.FullName, ($Item.Length / 1MB)) } else { Say "== no $f under $Out"; $Failed = 1 }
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
