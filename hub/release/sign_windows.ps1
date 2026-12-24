# Signs Windows programs as "Lightning Studio LLC" with Microsoft's Artifact
# Signing, on the Windows PC, and checks every signature. Both windows.ps1
# (the hub's, and the app's in app/release) call it, and Inno Setup calls it
# for the uninstaller and the installer (README.md here, "Signing for Windows").
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File sign_windows.ps1 -Check
#   powershell -NoProfile -ExecutionPolicy Bypass -File sign_windows.ps1 -Path <a program>
#
#   -Check  signs a scratch program and throws it away: whether the tools, the
#           sign-in and the account work (before a long build)
#   -Path   the files to sign, in place. One with a valid signature is left as
#           it is; one with a broken signature is refused.
#
# There is no key or password: Microsoft keeps the key and signs for whoever is
# signed in on the PC with `az login` and has the role "Artifact Signing
# Certificate Profile Signer". windows_signing.json beside this script (SIGN_METADATA
# of release.sh and desktop.sh) says which account and profile. The
# certificates last three days: the timestamp keeps a signature good.
param(
  [string[]]$Path = @(),
  [switch]$Check
)
$ErrorActionPreference = 'Stop'
$publisher = 'Lightning Studio LLC'
$metadata = Join-Path $PSScriptRoot 'windows_signing.json'

# SignTool, Microsoft's client library for it and the Azure CLI's folder.
function Get-SigningTools {
  # A 32-bit program's PowerShell is 32-bit too, and ProgramFiles is
  # "Program Files (x86)" there.
  $programs = $env:ProgramW6432
  $signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
    Where-Object { $_.Directory.Parent.Name -match '^10\.0\.\d+\.\d+$' } |
    Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1
  # The library doesn't work with SDK 20348's.
  if (-not $signtool -or ([version]$signtool.Directory.Parent.Name).Build -lt 22621) {
    throw 'no SignTool of Windows SDK 22621 or newer (its "Signing Tools")'
  }
  $library = @(
    "$env:LOCALAPPDATA\Microsoft\MicrosoftArtifactSigningClientTools",
    "$programs\Microsoft Artifact Signing Client Tools\bin\x64",
    "$programs\Microsoft Trusted Signing Client Tools\bin\x64"
  ) | ForEach-Object { Join-Path $_ 'Azure.CodeSigning.Dlib.dll' } | Where-Object { Test-Path $_ } | Select-Object -First 1
  if (-not $library) { throw 'no Azure.CodeSigning.Dlib.dll: winget install -e --id Microsoft.Azure.ArtifactSigningClientTools' }
  if (-not (Test-Path "$programs\dotnet\shared\Microsoft.NETCore.App\8.*")) { throw 'no x64 .NET 8 runtime' }
  $az = "$programs\Microsoft SDKs\Azure\CLI2\wbin"
  if (-not (Test-Path "$az\az.cmd")) { throw 'no Azure CLI: winget install -e --id Microsoft.AzureCLI' }
  return @{ SignTool = $signtool.FullName; Library = $library; Azure = $az }
}

# A native tool's output as text, its exit code in $LASTEXITCODE (Windows
# PowerShell turns stderr into errors that 'Stop' would end the script on).
function Invoke-Tool([scriptblock]$Command) {
  $ErrorActionPreference = 'Continue'
  & $Command 2>&1 | ForEach-Object { "$_" }
}

function Set-Signatures([string[]]$Files) {
  if (-not (Test-Path $metadata)) { throw "no $metadata (SIGN_METADATA names it)" }
  $tools = Get-SigningTools
  $env:Path = "$($tools.Azure);$env:Path" # the library starts `az` for its token
  $null = Invoke-Tool { az account get-access-token --scope 'https://codesigning.azure.net/.default' --output none --only-show-errors }
  if ($LASTEXITCODE -ne 0) {
    throw 'not signed in to Azure: on the PC, run az login --tenant <the signing account''s tenant>'
  }

  $unsigned = @()
  foreach ($file in $Files) {
    $signature = Get-AuthenticodeSignature -LiteralPath $file
    if ($signature.Status -eq 'NotSigned') { $unsigned += $file }
    elseif ($signature.Status -eq 'Valid') {
      Write-Output "as it is: $(Split-Path $file -Leaf) ($($signature.SignerCertificate.GetNameInfo('SimpleName', $false)))"
    } else { throw "$file has a signature Windows does not accept: $($signature.Status)" }
  }

  # Microsoft's service or its clock can miss a request: three tries.
  $left = $unsigned
  for ($try = 1; $left -and $try -le 3; $try++) {
    if ($try -gt 1) { Start-Sleep -Seconds 10 }
    $said = Invoke-Tool {
      & $tools.SignTool sign /fd SHA256 /tr http://timestamp.acs.microsoft.com /td SHA256 `
        /d 'Camstead' /du https://mycamstead.com /dlib $tools.Library /dmdf $metadata $left
    }
    $code = $LASTEXITCODE
    $left = @($left | Where-Object { (Get-AuthenticodeSignature -LiteralPath $_).Status -eq 'NotSigned' })
    if ($code -ne 0 -and $left) {
      Write-Output "try $($try): SignTool ended with $code"
      $said | Where-Object { $_ -match 'Error|Status:|0x[0-9a-fA-F]{8}' } | Select-Object -First 8 | ForEach-Object { "  $_" }
    }
  }
  if ($left) { throw "not signed: $(($left | Split-Path -Leaf) -join ', '). A 403 is the wrong Azure account or a missing role." }

  foreach ($file in $unsigned) {
    $name = Split-Path $file -Leaf
    $signature = Get-AuthenticodeSignature -LiteralPath $file
    if ($signature.Status -ne 'Valid') { throw "Windows does not accept the signature of $($name): $($signature.Status)" }
    $signer = $signature.SignerCertificate.GetNameInfo('SimpleName', $false)
    if ($signer -cne $publisher) { throw "$name is signed by $signer, not by $publisher" }
    if (-not $signature.TimeStamperCertificate) { throw "$name has no timestamp: its signature would end in three days" }
    $null = Invoke-Tool { & $tools.SignTool verify /pa /all $file }
    if ($LASTEXITCODE -ne 0) { throw "signtool verify refuses $name" }
    Write-Output "signed: $name"
  }
}

$scratch = $null
try {
  if ($Check) {
    $scratch = Join-Path $env:TEMP "camstead-sign-check-$([guid]::NewGuid().ToString('N')).dll"
    Add-Type -TypeDefinition 'public static class CamsteadSigningCheck {}' -OutputAssembly $scratch
    $Path = @($scratch)
  }
  if (-not $Path) { throw 'which files? -Path, or -Check' }
  $whole = @($Path | ForEach-Object { (Resolve-Path -LiteralPath $_).ProviderPath })
  Set-Signatures $whole
  exit 0
} catch {
  Write-Output "signing: $($_.Exception.Message)"
  exit 1
} finally {
  if ($scratch) { Remove-Item -Force $scratch -ErrorAction SilentlyContinue }
}
