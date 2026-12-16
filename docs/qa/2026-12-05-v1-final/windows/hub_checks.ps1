# On the PC (ship.sh hub puts it in %USERPROFILE%\camstead-hub-port beside
# src\ and the port folder's own Rust): the hub's checks as
# hub/agent-notes/platforms.md "macOS and Windows" lists them, one cargo at
# a time, -j 8, each only when at least -MinFreeGB of memory is free (someone
# may be working on the PC; it stops and says so otherwise). Every line goes to
# <Root>\out\<step>.log; the summary to <Root>\out\summary.txt.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File hub_checks.ps1 [-Steps fmt,clippy,test,python] [-MinFreeGB 16]
#
# Debug info in test builds is line tables only (CARGO_PROFILE_DEV_DEBUG):
# full PDBs took 186 GB of target\ and most of the link memory; the tests
# are the same.
param(
  [string]$Root = "$env:USERPROFILE\camstead-hub-port",
  [string[]]$Steps = @("fmt", "clippy", "test", "python"),
  [int]$MinFreeGB = 16
)
$ErrorActionPreference = "Stop"
# -File passes "a,b" as one string.
$Steps = @($Steps | ForEach-Object { $_ -split "," } | Where-Object { $_ })
$Toolchain = "1.98.1-x86_64-pc-windows-msvc"
$Tc = "$Root\rustup\toolchains\$Toolchain"
$env:RUSTUP_HOME = "$Root\rustup"
$env:CARGO_HOME = "$Root\cargo"
$env:RUSTUP_AUTO_INSTALL = "0"
$env:RUSTUP_TOOLCHAIN = $Toolchain
$env:CARGO_TARGET_DIR = "$Root\target"
$env:CARGO_INCREMENTAL = "0"
$env:CARGO_PROFILE_DEV_DEBUG = "line-tables-only"
$env:PATH = "$Tc\bin;$env:PATH"
$env:RUSTC = "$Tc\bin\rustc.exe"
$env:RUSTDOC = "$Tc\bin\rustdoc.exe"
if (-not $env:CMAKE_GENERATOR) { $env:CMAKE_GENERATOR = "Visual Studio 17 2022" }
New-Item -ItemType Directory -Force "$Root\out" | Out-Null
$Summary = "$Root\out\summary.txt"
function Say([string]$Line) { Write-Host $Line; Add-Content -Encoding utf8 $Summary $Line }
function FreeGB { [math]::Round((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1MB, 1) }

$Commands = @{
  fmt    = @("fmt", "--all", "--", "--check")
  clippy = @("clippy", "--workspace", "--all-targets", "-j", "8", "--", "-D", "warnings")
  test   = @("test", "--workspace", "--no-fail-fast", "-j", "8")
}
$Failed = 0
Push-Location "$Root\src\hub"
try {
  foreach ($Step in $Steps) {
    $Free = FreeGB
    if ($Free -lt $MinFreeGB) { Say "== $Step not started: $Free GB free (< $MinFreeGB)"; $Failed = 1; break }
    $Log = "$Root\out\$Step.log"
    $Started = Get-Date
    Say "== $Step ($Free GB free, $(Get-Date -Format s))"
    $ErrorActionPreference = "Continue"
    if ($Step -eq "python") {
      & python -m unittest discover -s drivers/sample-python *> $Log
    } else {
      & "$Tc\bin\cargo.exe" @($Commands[$Step]) *> $Log
    }
    $Code = $LASTEXITCODE
    $ErrorActionPreference = "Stop"
    if ($Code -ne 0) { $Failed = 1 }
    Say ("== {0} exit {1} after {2:n0} s" -f $Step, $Code, ((Get-Date) - $Started).TotalSeconds)
    if ($Step -eq "test") {
      $p = 0; $f = 0; $i = 0
      foreach ($m in (Select-String -Path $Log -Pattern 'test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored')) {
        $p += [int]$m.Matches[0].Groups[1].Value; $f += [int]$m.Matches[0].Groups[2].Value; $i += [int]$m.Matches[0].Groups[3].Value
      }
      Say "== test totals: $p passed, $f failed, $i ignored"
      Select-String -Path $Log -Pattern '^test .* FAILED$|^error: test failed|^    [a-z_:]+$' | ForEach-Object { Say "   $($_.Line)" }
    }
    if ($Step -eq "python") { Select-String -Path $Log -Pattern '^Ran |^OK|^FAILED' | ForEach-Object { Say "   $($_.Line)" } }
  }
} finally { Pop-Location }
Say "== done, failed=$Failed"
exit $Failed
