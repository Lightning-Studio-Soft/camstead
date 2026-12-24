# On the Windows PC (desktop.sh windows copies it, camstead.iss and src.tar to
# <Root>\release): the app's Windows release build with the hub library
# inside, and its installer, <Root>\release\out\camstead-<version>-windows-x86_64-setup.exe
# (README.md here, "Windows").
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File windows.ps1 -Root "$env:USERPROFILE\camstead-app-release" -Version 0.1.0 -Build 23 [-HubRoot "$env:USERPROFILE\camstead-hub-release"] [-InstallInno] [-ArtifactSigning] [-PackOnly -Commit <sha>] [-SignThumbprint <sha1>]
#
# What it uses, all in folders of their own (nothing system-wide):
# - Flutter 3.47.5, its pub cache and NASM in <Root> (the desktop clients'
#   setup.ps1, docs/qa/2026-10-26-desktop-clients/windows);
# - Rust 1.98.1 in -HubRoot (hub/release/windows.ps1 -InstallRust), for
#   the hub library (camstead_embed.dll, the MSVC runtime linked statically);
# - Inno Setup 7.1.0 in <Root>\innosetup: -InstallInno installs it there,
#   portable and for this user only (no uninstaller, no Start menu, no
#   registry), from jrsoftware's GitHub release checked by sha256.
# -ArtifactSigning  signs every program of the app (a copy, never Flutter's
#                  build folder), the uninstaller and the installer as Lightning
#                  Studio LLC with Microsoft's Artifact Signing
#                  (sign_windows.ps1 beside this script), tried before the
#                  build. Owner only.
# -PackOnly        builds nothing: packs what is built there already from
#                  -Commit (signing failed after the build, or came later).
# -SignThumbprint  signs camstead.exe, every DLL beside it that has no valid
#                  signature, the installer and its uninstaller with that
#                  code-signing certificate from the current user's store
#                  (signtool from the Windows SDK, SHA-256, an RFC 3161
#                  timestamp). Owner only.
param(
  [Parameter(Mandatory = $true)][string]$Root,
  [Parameter(Mandatory = $true)][string]$Version,
  [Parameter(Mandatory = $true)][string]$Build,
  [string]$HubRoot = "$env:USERPROFILE\camstead-hub-release",
  [switch]$InstallInno,
  [switch]$ArtifactSigning,
  [switch]$PackOnly,
  [string]$Commit = "",
  [string]$SignThumbprint = ""
)
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
if ($ArtifactSigning -and $SignThumbprint) { throw "-ArtifactSigning or -SignThumbprint, not both" }
$Root = (Resolve-Path $Root).Path
$Rel = "$Root\release"
$Src = "$Rel\src"
$App = "$Src\app"
$Out = "$Rel\out"
$Inno = "$Root\innosetup"
$Flutter = "$Root\flutter\bin\flutter.bat"
$Signer = "$PSScriptRoot\sign_windows.ps1"
$Release = "$App\build\windows\x64\runner\Release"
if (-not (Test-Path $Flutter)) { throw "no Flutter in $Root\flutter (setup.ps1 first)" }

if ($ArtifactSigning) {
  Write-Host "== signing: a try first"
  & $Signer -Check
  if ($LASTEXITCODE -ne 0) { throw "nothing can be signed, so nothing was built" }
}

if ($PackOnly) {
  $Built = "$(Get-Content "$Src\dist\COMMIT" -ErrorAction SilentlyContinue)".Trim()
  if (-not $Commit -or $Built -ne $Commit) { throw "what is built there is '$Built', not '$Commit'" }
  $BuiltVersion = (Get-Item "$Release\camstead.exe").VersionInfo.ProductVersion
  if ($BuiltVersion -ne "$Version+$Build") { throw "what is built there is $BuiltVersion, not $Version+$Build" }
  Write-Host "== what is built already ($BuiltVersion, $Built)"
} elseif (Test-Path "$Rel\src.tar") {
  if (Test-Path $Src) { Remove-Item -Recurse -Force $Src }
  New-Item -ItemType Directory $Src | Out-Null
  tar -xf "$Rel\src.tar" -C $Src
  if ($LASTEXITCODE -ne 0) { throw "tar failed ($LASTEXITCODE)" }
  Remove-Item "$Rel\src.tar"
}
if (-not (Test-Path "$App\pubspec.yaml")) { throw "no sources in $Src (desktop.sh windows ships them)" }

# ---------------------------------------------------------------- Inno Setup
# jrsoftware/issrc release is-7_1_0 (2026-08-12); GitHub's sha256, 2026-10-27.
$InnoVersion = "7.1.0"
$InnoSha256 = "0362a383ed217d4c4239b5933866dd96d3eb2102737da92f80f6057a4b40df2f"
if (-not (Test-Path "$Inno\ISCC.exe")) {
  if (-not $InstallInno) {
    Write-Host "Inno Setup is not in $Inno. Install it there (portable, this user only) with:"
    Write-Host "  powershell -NoProfile -ExecutionPolicy Bypass -File $Rel\windows.ps1 -Root $Root -Version $Version -Build $Build -InstallInno"
    exit 3
  }
  $Setup = "$Rel\innosetup-$InnoVersion-x64.exe"
  Invoke-WebRequest -UseBasicParsing "https://github.com/jrsoftware/issrc/releases/download/is-$($InnoVersion -replace '\.', '_')/innosetup-$InnoVersion-x64.exe" -OutFile $Setup
  $Got = (Get-FileHash -Algorithm SHA256 $Setup).Hash.ToLower()
  if ($Got -ne $InnoSha256) { Remove-Item $Setup; throw "Inno Setup sha256 mismatch: $Got" }
  Write-Host "== Inno Setup $InnoVersion into $Inno (portable, current user)"
  $P = Start-Process -FilePath $Setup -Wait -PassThru -ArgumentList @(
    "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-", "/CURRENTUSER", "/PORTABLE=1",
    "/NOICONS", "/TASKS=`"`"", "/DIR=`"$Inno`"", "/LOG=`"$Rel\innosetup-install.log`"")
  Remove-Item $Setup
  if ($P.ExitCode -ne 0 -or -not (Test-Path "$Inno\ISCC.exe")) { throw "Inno Setup install failed ($($P.ExitCode)); see $Rel\innosetup-install.log" }
}
Write-Host "== $(& "$Inno\ISCC.exe" /? 2>&1 | Select-String -Pattern 'Inno Setup' | Select-Object -First 1)"

if (-not $PackOnly) {
  # ---------------------------------------------------------- the hub library
  $Toolchain = "1.98.1-x86_64-pc-windows-msvc"
  $Tc = "$HubRoot\rustup\toolchains\$Toolchain"
  if (-not (Test-Path "$Tc\bin\cargo.exe")) { throw "no Rust $Toolchain in $HubRoot (hub/release/windows.ps1 -InstallRust, owner's OK)" }
  $env:RUSTUP_HOME = "$HubRoot\rustup"
  $env:CARGO_HOME = "$HubRoot\cargo"
  $env:RUSTUP_AUTO_INSTALL = "0"
  $env:RUSTUP_TOOLCHAIN = $Toolchain
  $env:CARGO_TARGET_DIR = "$Rel\target-embed"
  $env:CARGO_INCREMENTAL = "0"
  $env:RUSTC = "$Tc\bin\rustc.exe"
  $env:RUSTDOC = "$Tc\bin\rustdoc.exe"
  # CMake before 4.2 has no "Visual Studio 18 2026" generator (hub/agent-notes/platforms.md).
  if (-not $env:CMAKE_GENERATOR) { $env:CMAKE_GENERATOR = "Visual Studio 17 2022" }
  # A fresh Windows needs no Visual C++ Redistributable.
  $env:RUSTFLAGS = "-C target-feature=+crt-static"
  $SavedPath = $env:PATH
  $env:PATH = "$Tc\bin;$env:PATH"
  Write-Host "== the hub library (camstead_embed.dll) with $HubRoot's Rust"
  Push-Location "$Src\hub"
  try {
    $ErrorActionPreference = "Continue"
    & "$Tc\bin\cargo.exe" build --locked --profile embed -p camstead-embed 2>&1 | ForEach-Object { "$_" } |
      Where-Object { $_ -notmatch "^\s+(Compiling|Checking|Fresh)" }
    $Code = $LASTEXITCODE
    $ErrorActionPreference = "Stop"
    if ($Code -ne 0) { throw "cargo build failed ($Code)" }
  } finally { Pop-Location }
  $env:PATH = $SavedPath
  Remove-Item Env:RUSTFLAGS, Env:RUSTC, Env:RUSTDOC, Env:RUSTUP_TOOLCHAIN, Env:CARGO_TARGET_DIR
  $Native = "$App\packages\camstead_hub_native\native\windows-x64"
  New-Item -ItemType Directory -Force $Native | Out-Null
  Copy-Item -Force "$Rel\target-embed\embed\camstead_embed.dll" "$Native\camstead_embed.dll"

  # ------------------------------------------------------------ the app build
  $env:PUB_CACHE = "$Root\pub-cache"
  $env:FLUTTER_SUPPRESS_ANALYTICS = "true"
  $env:PATH = "$Root\flutter\bin;$Root\nasm;C:\Program Files\Git\cmd;$env:PATH"
  function Flutter([string[]]$FlutterArgs) {
    Write-Host "== flutter $($FlutterArgs -join ' ')"
    $ErrorActionPreference = "Continue"
    & $Flutter @FlutterArgs 2>&1 | ForEach-Object { "$_" }
    $Code = $LASTEXITCODE
    $ErrorActionPreference = "Stop"
    if ($Code -ne 0) { throw "flutter $($FlutterArgs[0]) failed ($Code)" }
  }
  Push-Location $App
  try {
    Flutter @("pub", "get", "--enforce-lockfile")
    Flutter @("build", "windows", "--release", "--dart-define-from-file=env\release.json", "--build-name=$Version", "--build-number=$Build")
  } finally { Pop-Location }
}
foreach ($f in @("camstead.exe", "camstead_embed.dll", "flutter_windows.dll")) {
  if (-not (Test-Path "$Release\$f")) { throw "no $f in $Release" }
}

# ------------------------------------------------------------------ signing
$SignArgs = @()
$SourceDir = $Release
$Stage = "$Rel\stage"
if ($ArtifactSigning) {
  # A copy, never Flutter's build folder. A program is told by its first
  # bytes ("MZ"), whatever its name.
  if (Test-Path $Stage) { Remove-Item -Recurse -Force $Stage }
  Copy-Item -Recurse $Release $Stage
  $SourceDir = $Stage
  $Programs = @(Get-ChildItem $Stage -File -Recurse | Where-Object {
      $Bytes = [IO.File]::OpenRead($_.FullName)
      try { $Bytes.ReadByte() -eq 0x4D -and $Bytes.ReadByte() -eq 0x5A } finally { $Bytes.Dispose() }
    } | ForEach-Object { $_.FullName })
  Write-Host "== signing $($Programs.Count) programs of the app"
  & $Signer -Path $Programs
  if ($LASTEXITCODE -ne 0) { throw "the app is not signed: once that works, run it again with PACK_ONLY=1" }
  # ISCC has the uninstaller, then the installer signed by this ($q is its
  # quotation mark, $f the file, quoted).
  $SignArgs = @("/DSign", "/Scamstead=powershell.exe -NoProfile -ExecutionPolicy Bypass -File `$q$Signer`$q -Path `$f")
} elseif ($SignThumbprint) {
  $Signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" | Sort-Object FullName | Select-Object -Last 1
  if (-not $Signtool) { throw "signtool.exe not found (Windows SDK)" }
  $Sign = @("sign", "/sha1", $SignThumbprint, "/fd", "sha256", "/tr", "http://timestamp.digicert.com", "/td", "sha256")
  $Files = Get-ChildItem -Recurse $Release -Include *.exe, *.dll | Where-Object { (Get-AuthenticodeSignature $_.FullName).Status -ne "Valid" }
  foreach ($f in $Files) {
    & $Signtool.FullName @Sign $f.FullName
    if ($LASTEXITCODE -ne 0) { throw "signtool failed on $($f.Name) ($LASTEXITCODE)" }
  }
  # ISCC's sign tool, for the installer and its uninstaller ($f: the file).
  $SignArgs = @("/DSign", "/Scamstead=`$q$($Signtool.FullName)`$q $($Sign -join ' ') `$f")
}

# ---------------------------------------------------------------- installer
New-Item -ItemType Directory -Force $Out | Out-Null
$Name = "camstead-$Version-windows-x86_64-setup.exe"
if (Test-Path "$Out\$Name") { Remove-Item -Force "$Out\$Name" }
Write-Host "== ISCC camstead.iss"
$ErrorActionPreference = "Continue"
& "$Inno\ISCC.exe" /Qp "/DAppVersion=$Version" "/DAppBuild=$Build" "/DSourceDir=$SourceDir" "/DRepoRoot=$Src" "/DOutputDir=$Out" @SignArgs "$Rel\camstead.iss" 2>&1 | ForEach-Object { "$_" }
$Code = $LASTEXITCODE
$ErrorActionPreference = "Stop"
if ($Code -ne 0 -or -not (Test-Path "$Out\$Name")) { throw "ISCC failed ($Code)" }
$Setup = Get-Item "$Out\$Name"
$AppSignature = (Get-AuthenticodeSignature "$SourceDir\camstead.exe").Status
$SetupSignature = (Get-AuthenticodeSignature $Setup.FullName).Status
if ($ArtifactSigning) {
  if ($SetupSignature -ne "Valid") { throw "the installer is not signed: $SetupSignature" }
  Remove-Item -Recurse -Force $Stage
}
Write-Host ("== {0} ({1:n1} MB)" -f $Setup.FullName, ($Setup.Length / 1MB))
Write-Host "camstead.exe signature: $AppSignature"
Write-Host "installer signature: $SetupSignature"
Write-Host "sha256: $((Get-FileHash -Algorithm SHA256 $Setup.FullName).Hash.ToLower())  $Name"
