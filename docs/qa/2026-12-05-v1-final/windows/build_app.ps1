# On the PC (ship.sh app puts it in %USERPROFILE%\camstead-v1 beside src\):
# the desktop app's Windows installer the way .github/workflows/build.yml's
# desktop-windows job makes it (no secrets: unsigned, env\prod.example.json),
# then the app's tests. Steps, in order (-Steps picks some):
#   inno     Inno Setup 7.1.0, portable, into <Root>\innosetup, its sha256
#            checked against the workflow's (once);
#   embed    the hub library: cargo build --locked --profile embed
#            -p camstead-embed, +crt-static, -j 8;
#   flutter  pub get --enforce-lockfile, flutter build windows --release;
#   runner   the runner's C++ tests (firewall rules), built after flutter;
#   iscc     the installer into <Root>\out\installer, with its sha256;
#   test     flutter test --exclude-tags demo-assets --concurrency 8.
# Each starts only when -MinFreeGB of memory is free (someone may be working on
# the PC). Tools that aren't in <Root>: the port folder's Rust
# (camstead-hub-port), and camstead-app-release's Flutter 3.47.5, NASM 3.02
# and pub cache (portable, in those folders; nothing system-wide). Every
# line goes to <Root>\out\<step>.log, the summary to <Root>\out\summary.txt.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File build_app.ps1 [-Steps inno,embed,flutter,runner,iscc,test] [-MinFreeGB 16]
param(
  [string]$Root = "$env:USERPROFILE\camstead-v1",
  [string]$Rust = "$env:USERPROFILE\camstead-hub-port",
  [string]$Tools = "$env:USERPROFILE\camstead-app-release",
  [string[]]$Steps = @("inno", "embed", "flutter", "runner", "iscc", "test"),
  [int]$MinFreeGB = 16,
  [string]$Build = ""
)
$ErrorActionPreference = "Stop"
# -File passes "a,b" as one string.
$Steps = @($Steps | ForEach-Object { $_ -split "," } | Where-Object { $_ })
$Src = "$Root\src"
$App = "$Src\app"
$Out = "$Root\out"
New-Item -ItemType Directory -Force $Out | Out-Null
$Summary = "$Out\summary.txt"
function Say([string]$Line) { Write-Host $Line; Add-Content -Encoding utf8 $Summary $Line }
function FreeGB { [math]::Round((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1MB, 1) }
# Runs a native command, every line to the step's log; returns its exit code.
function Run([string]$Step, [string]$Exe, [string[]]$Arguments) {
  $ErrorActionPreference = "Continue"
  & $Exe @Arguments *>> "$Out\$Step.log"
  $Code = $LASTEXITCODE
  $ErrorActionPreference = "Stop"
  return $Code
}

$Version = (Select-String -Path "$App\pubspec.yaml" -Pattern '^version: *([0-9.]+)\+([0-9]+)').Matches[0]
$AppVersion = $Version.Groups[1].Value
if (-not $Build) { $Build = $Version.Groups[2].Value }
$Toolchain = "1.98.1-x86_64-pc-windows-msvc"
$Tc = "$Rust\rustup\toolchains\$Toolchain"
$Flutter = "$Tools\flutter\bin\flutter.bat"
$env:PUB_CACHE = "$Tools\pub-cache"
$env:FLUTTER_SUPPRESS_ANALYTICS = "true"
$env:PATH = "$Tools\flutter\bin;$Tools\nasm;C:\Program Files\Git\cmd;$env:PATH"

$Failed = 0
foreach ($Step in $Steps) {
  $Free = FreeGB
  if ($Free -lt $MinFreeGB) { Say "== $Step not started: $Free GB free (< $MinFreeGB)"; $Failed = 1; break }
  Remove-Item -Force -ErrorAction SilentlyContinue "$Out\$Step.log"
  $Started = Get-Date
  Say "== $Step ($Free GB free, $(Get-Date -Format s), $AppVersion+$Build)"
  $Code = 0
  switch ($Step) {
    "inno" {
      $Inno = "$Root\innosetup"
      if (Test-Path "$Inno\ISCC.exe") { Say "   already in $Inno"; break }
      $Setup = "$Root\innosetup-7.1.0-x64.exe"
      Invoke-WebRequest -UseBasicParsing "https://github.com/jrsoftware/issrc/releases/download/is-7_1_0/innosetup-7.1.0-x64.exe" -OutFile $Setup
      $Got = (Get-FileHash -Algorithm SHA256 $Setup).Hash.ToLower()
      Say "   sha256 $Got"
      if ($Got -ne "0362a383ed217d4c4239b5933866dd96d3eb2102737da92f80f6057a4b40df2f") { Remove-Item $Setup; throw "Inno Setup sha256 mismatch" }
      $P = Start-Process -FilePath $Setup -Wait -PassThru -ArgumentList @("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-", "/CURRENTUSER", "/PORTABLE=1", "/NOICONS", "/TASKS=`"`"", "/DIR=`"$Inno`"")
      Remove-Item $Setup
      $Code = $P.ExitCode
      if (-not (Test-Path "$Inno\ISCC.exe")) { $Code = 1 }
    }
    "embed" {
      $env:RUSTUP_HOME = "$Rust\rustup"; $env:CARGO_HOME = "$Rust\cargo"; $env:RUSTUP_AUTO_INSTALL = "0"
      $env:RUSTUP_TOOLCHAIN = $Toolchain; $env:RUSTC = "$Tc\bin\rustc.exe"; $env:RUSTDOC = "$Tc\bin\rustdoc.exe"
      $env:CARGO_TARGET_DIR = "$Root\target"; $env:CARGO_INCREMENTAL = "0"
      if (-not $env:CMAKE_GENERATOR) { $env:CMAKE_GENERATOR = "Visual Studio 17 2022" }
      $env:RUSTFLAGS = "-C target-feature=+crt-static"
      Push-Location "$Src\hub"
      $Code = Run $Step "$Tc\bin\cargo.exe" @("build", "--locked", "--profile", "embed", "-p", "camstead-embed", "-j", "8")
      Pop-Location
      Remove-Item Env:RUSTFLAGS
      if ($Code -eq 0) {
        $Native = "$App\packages\camstead_hub_native\native\windows-x64"
        New-Item -ItemType Directory -Force $Native | Out-Null
        Copy-Item -Force "$Root\target\embed\camstead_embed.dll" "$Native\camstead_embed.dll"
        $Dll = Get-Item "$Native\camstead_embed.dll"
        Say ("   camstead_embed.dll {0:n1} MB, sha256 {1}" -f ($Dll.Length / 1MB), (Get-FileHash -Algorithm SHA256 $Dll).Hash.ToLower())
      }
    }
    "flutter" {
      Copy-Item -Force "$App\env\prod.example.json" "$App\env\release.json"
      Push-Location $App
      $Code = Run $Step $Flutter @("pub", "get", "--enforce-lockfile")
      if ($Code -eq 0) {
        $Code = Run $Step $Flutter @("build", "windows", "--release", "--dart-define-from-file=env\release.json", "--build-name=$AppVersion", "--build-number=$Build")
      }
      Pop-Location
      Remove-Item -Force -ErrorAction SilentlyContinue "$App\env\release.json"
      $Release = "$App\build\windows\x64\runner\Release"
      foreach ($f in @("camstead.exe", "camstead_embed.dll")) {
        $Item = Get-ChildItem -Recurse $Release -Filter $f -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($Item) { Say ("   {0} ({1:n1} MB)" -f $Item.FullName.Substring($Root.Length + 1), ($Item.Length / 1MB)) } else { Say "   no $f in the Release folder"; $Code = 1 }
      }
    }
    "runner" {
      # The runner's C++ tests (app/windows/runner/firewall_rules_test.cpp),
      # built in the flutter step's CMake tree with the Visual Studio CMake.
      $Vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -property installationPath
      $CMake = "$Vs\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe"
      $Code = Run $Step $CMake @("--build", "$App\build\windows\x64", "--config", "Release", "--target", "runner_tests", "--", "/m:8")
      if ($Code -eq 0) {
        $Code = Run $Step "$App\build\windows\x64\runner\Release\runner_tests.exe" @()
        Get-Content "$Out\runner.log" -Tail 1 | ForEach-Object { Say "   $_" }
      }
    }
    "iscc" {
      $Installer = "$Out\installer"
      if (Test-Path $Installer) { Remove-Item -Recurse -Force $Installer }
      New-Item -ItemType Directory -Force $Installer | Out-Null
      $Code = Run $Step "$Root\innosetup\ISCC.exe" @("/Qp", "/DAppVersion=$AppVersion", "/DAppBuild=$Build", "/DSourceDir=$App\build\windows\x64\runner\Release", "/DRepoRoot=$Src", "/DOutputDir=$Installer", "$App\release\camstead.iss")
      Get-ChildItem "$Installer\*-setup.exe" -ErrorAction SilentlyContinue | ForEach-Object {
        Say ("   {0} {1:n1} MB, sha256 {2}, signature {3}" -f $_.Name, ($_.Length / 1MB), (Get-FileHash -Algorithm SHA256 $_.FullName).Hash.ToLower(), (Get-AuthenticodeSignature $_.FullName).Status)
      }
    }
    "test" {
      Push-Location $App
      $Code = Run $Step $Flutter @("test", "--exclude-tags", "demo-assets", "--concurrency", "8", "--reporter", "expanded")
      Pop-Location
      # The expanded reporter's last line: "+N ~S -F: Some tests failed." or "+N ~S: All tests passed!"
      Get-Content "$Out\test.log" -Tail 400 | Select-String -Pattern '^\d\d:\d\d \+\d+' | Select-Object -Last 1 | ForEach-Object { Say "   $($_.Line)" }
      Select-String -Path "$Out\test.log" -Pattern '\[E\]$' | ForEach-Object { Say "   $($_.Line)" }
    }
    default { throw "no step $Step" }
  }
  if ($Code -ne 0) { $Failed = 1 }
  Say ("== {0} exit {1} after {2:n0} s" -f $Step, $Code, ((Get-Date) - $Started).TotalSeconds)
  if ($Code -ne 0 -and $Step -ne "test") { break }
}
Say "== done, failed=$Failed"
exit $Failed
