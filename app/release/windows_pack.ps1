# The desktop app's Windows installer from its Release folder, signed or not:
# windows.ps1 (a build on the Windows PC) and the `windows-package` job of
# .github/workflows/build.yml both run it.
#
#   windows_pack.ps1 -SourceDir <Release folder> -RepoRoot <sources> -Out <dir> -Iscc <ISCC.exe> -Version 0.1.0 -Build 23 [-ArtifactSigning -Signer <sign_windows.ps1>] [-SignCommand <command>]
#
# -ArtifactSigning  signs every program of the app (in a copy, <Out>-stage,
#                  never in Flutter's build folder), the uninstaller and the
#                  installer with -Signer (hub/release/sign_windows.ps1), and
#                  stops unless Windows accepts the installer's signature.
# -SignCommand     another command that signs the uninstaller and the installer,
#                  with ISCC's $q (a quotation mark) and $f (the file).
param(
  [Parameter(Mandatory = $true)][string]$SourceDir,
  [Parameter(Mandatory = $true)][string]$RepoRoot,
  [Parameter(Mandatory = $true)][string]$Out,
  [Parameter(Mandatory = $true)][string]$Iscc,
  [Parameter(Mandatory = $true)][string]$Version,
  [Parameter(Mandatory = $true)][string]$Build,
  [switch]$ArtifactSigning,
  [string]$Signer = "$PSScriptRoot\sign_windows.ps1",
  [string]$SignCommand = ""
)
$ErrorActionPreference = "Stop"
foreach ($f in @("camstead.exe", "camstead_embed.dll", "flutter_windows.dll")) {
  if (-not (Test-Path "$SourceDir\$f")) { throw "no $f in $SourceDir" }
}
New-Item -ItemType Directory -Force $Out | Out-Null

$Stage = "$Out-stage"
if ($ArtifactSigning) {
  $Signer = (Resolve-Path $Signer).Path
  if (Test-Path $Stage) { Remove-Item -Recurse -Force $Stage }
  Copy-Item -Recurse $SourceDir $Stage
  $SourceDir = $Stage
  # A program is told by its first bytes ("MZ"), whatever its name.
  $Programs = @(Get-ChildItem $Stage -File -Recurse | Where-Object {
      $Bytes = [IO.File]::OpenRead($_.FullName)
      try { $Bytes.ReadByte() -eq 0x4D -and $Bytes.ReadByte() -eq 0x5A } finally { $Bytes.Dispose() }
    } | ForEach-Object { $_.FullName })
  Write-Host "== signing $($Programs.Count) programs of the app"
  & $Signer -Path $Programs
  if ($LASTEXITCODE -ne 0) { throw "the app is not signed (on the Windows PC, once that works: PACK_ONLY=1)" }
  $SignCommand = "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `$q$Signer`$q -Path `$f"
}
$SignArgs = @()
if ($SignCommand) { $SignArgs = @("/DSign", "/Scamstead=$SignCommand") }

$Name = "camstead-$Version-windows-x86_64-setup.exe"
if (Test-Path "$Out\$Name") { Remove-Item -Force "$Out\$Name" }
Write-Host "== ISCC camstead.iss"
$ErrorActionPreference = "Continue"
& $Iscc /Qp "/DAppVersion=$Version" "/DAppBuild=$Build" "/DSourceDir=$SourceDir" "/DRepoRoot=$RepoRoot" "/DOutputDir=$Out" @SignArgs "$PSScriptRoot\camstead.iss" 2>&1 | ForEach-Object { "$_" }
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
