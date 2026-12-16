# On the PC, over SSH (README.md in the folder above): the installer as a
# user runs it, silently. It installs for this user, checks the files, the
# Start menu shortcut (its app id and toast activator), the camstead://
# keys, the uninstall entry and that setup asks for no administrator; then
# it plays what the app writes while it's the hub (the Run entry, its
# Startup apps state, the notification keys, the two firewall rules, plus
# a rule of the same name for another program, which must stay),
# uninstalls, and checks that all of Camstead's is gone. An SSH session on
# this PC is elevated, so the uninstaller's administrator prompt for the
# firewall passes without a window; in a user's session Windows asks.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File install_check.ps1 -Setup <camstead-…-setup.exe>
param([Parameter(Mandatory = $true)][string]$Setup)
$ErrorActionPreference = "Stop"
$Setup = (Resolve-Path $Setup).Path
$Dir = "$env:LOCALAPPDATA\Programs\Camstead"
$Exe = "$Dir\camstead.exe"
$Lnk = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Camstead.lnk"
$Uninst = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{9E202336-A95E-4656-808D-472C6CE530A4}_is1"
$Clsid = "HKCU:\Software\Classes\CLSID\{d9f30b07-5a72-4c4c-9904-8b7774912d41}"
$Run = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
$Approved = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
$Aumid = "HKCU:\Software\Classes\AppUserModelId\LightningStudio.Camstead"
$Backup = "HKCU:\Software\Microsoft\Windows\CurrentVersion\PushNotifications\Backup\LightningStudio.Camstead"
$Other = "C:\Users\Public\not-camstead\camstead.exe"
$Fail = 0
function Check([string]$What, [bool]$Ok, [string]$Detail = "") {
  $mark = if ($Ok) { "ok  " } else { "FAIL" }
  if (-not $Ok) { $script:Fail = 1 }
  Write-Host "  $mark $What$(if ($Detail) { ": $Detail" })"
}
# The "Camstead hub" rules for $Program, as netsh (and the uninstaller) sees them.
function Rules([string]$Program) {
  @(netsh advfirewall firewall show rule name="Camstead hub" verbose | Where-Object {
      $_ -match '^Program:\s+(.+)$' -and $Matches[1].Trim() -eq $Program })
}
if (Test-Path $Dir) { throw "Camstead is already installed in ${Dir}, uninstall it first" }

Write-Host "== $(Split-Path -Leaf $Setup) ($([math]::Round((Get-Item $Setup).Length / 1MB, 1)) MB), signature $((Get-AuthenticodeSignature $Setup).Status)"
$Bytes = [IO.File]::ReadAllBytes($Setup)
$Text = [Text.Encoding]::ASCII.GetString($Bytes)
$Level = [regex]::Match($Text, 'requestedExecutionLevel level="([a-zA-Z]+)"').Groups[1].Value
Check "setup's manifest asks for no administrator" ($Level -eq "asInvoker") "requestedExecutionLevel=$Level"

Write-Host "== install (/VERYSILENT, this user)"
$Log = "$env:TEMP\camstead-setup.log"
$P = Start-Process -FilePath $Setup -ArgumentList @("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/LOG=`"$Log`"") -Wait -PassThru
Check "setup exit code" ($P.ExitCode -eq 0) "$($P.ExitCode)"
$Mode = (Select-String -Path $Log -Pattern "Administrative install mode: (\w+)").Matches.Groups[1].Value
Check "per-user install mode" ($Mode -eq "No") "Administrative install mode: $Mode"
foreach ($f in @("camstead.exe", "flutter_windows.dll", "camstead_embed.dll", "data\icudtl.dat", "data\app.so", "LICENSE.txt", "NOTICE.txt", "unins000.exe")) {
  Check "file $f" (Test-Path "$Dir\$f")
}
$Ver = (Get-Item $Exe).VersionInfo
Check "camstead.exe version info" ($Ver.CompanyName -eq "Lightning Studio LLC") "$($Ver.ProductName) $($Ver.ProductVersion), $($Ver.CompanyName)"

Check "Start menu shortcut" (Test-Path $Lnk) $Lnk
$Target = (New-Object -ComObject WScript.Shell).CreateShortcut($Lnk).TargetPath
Check "shortcut target" ($Target -eq $Exe) $Target
$Folder = (New-Object -ComObject Shell.Application).Namespace((Split-Path $Lnk))
$Item = $Folder.ParseName((Split-Path -Leaf $Lnk))
$Id = $Item.ExtendedProperty("System.AppUserModel.ID")
Check "shortcut AppUserModelID" ($Id -eq "LightningStudio.Camstead") $Id
$Toast = "$($Item.ExtendedProperty('System.AppUserModel.ToastActivatorCLSID'))"
Check "shortcut toast activator" ($Toast -match "d9f30b07-5a72-4c4c-9904-8b7774912d41") $Toast

$Proto = Get-ItemProperty "HKCU:\Software\Classes\camstead"
Check "camstead:// URL Protocol" (($Proto.'(default)' -eq "URL:Camstead") -and ($null -ne $Proto.'URL Protocol')) "$($Proto.'(default)')"
$Cmd = (Get-ItemProperty "HKCU:\Software\Classes\camstead\shell\open\command").'(default)'
Check "camstead:// open command" ($Cmd -eq "`"$Exe`" `"%1`"") $Cmd
$Server = (Get-ItemProperty "$Clsid\LocalServer32").'(default)'
Check "toast activator's COM server" ($Server -eq "`"$Exe`"") $Server
$U = Get-ItemProperty $Uninst
Check "uninstall entry" ($U.DisplayName -eq "Camstead") "$($U.DisplayName) $($U.DisplayVersion), $($U.Publisher), $($U.InstallLocation)"
Check "no Run entry from the installer" ($null -eq (Get-ItemProperty $Run -Name Camstead -ErrorAction SilentlyContinue))

Write-Host "== what the app writes while it's the hub (played here)"
Set-ItemProperty $Run -Name Camstead -Value "`"$Exe`" --hidden"
New-Item -Force $Approved | Out-Null
Set-ItemProperty $Approved -Name Camstead -Value ([byte[]](2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0)) -Type Binary
New-Item -Force $Aumid | Out-Null
Set-ItemProperty $Aumid -Name DisplayName -Value "Camstead"
New-Item -Force $Backup | Out-Null
Set-ItemProperty $Backup -Name appType -Value "app:desktop"
New-NetFirewallRule -DisplayName "Camstead hub" -Direction Inbound -Program $Exe -Protocol TCP -LocalPort 8443 -Profile Private -Action Allow | Out-Null
New-NetFirewallRule -DisplayName "Camstead hub" -Direction Inbound -Program $Exe -Protocol UDP -LocalPort 8555 -Profile Private -Action Allow | Out-Null
New-NetFirewallRule -DisplayName "Camstead hub" -Direction Inbound -Program $Other -Protocol TCP -LocalPort 8443 -Profile Private -Action Allow | Out-Null
Check "two firewall rules for the installed app" ((Rules $Exe).Count -eq 2)
Check "one for another program" ((Rules $Other).Count -eq 1)

Write-Host "== uninstall (/VERYSILENT)"
Start-Process -FilePath "$Dir\unins000.exe" -ArgumentList @("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART") -Wait
# The uninstaller runs from a copy in %TEMP%; wait for it to finish.
for ($i = 0; $i -lt 60 -and (Test-Path $Dir); $i++) { Start-Sleep 1 }
Check "install folder gone" (-not (Test-Path $Dir))
Check "shortcut gone" (-not (Test-Path $Lnk))
Check "camstead:// keys gone" (-not (Test-Path "HKCU:\Software\Classes\camstead"))
Check "toast activator gone" (-not (Test-Path $Clsid))
Check "uninstall entry gone" (-not (Test-Path $Uninst))
Check "Run entry gone" ($null -eq (Get-ItemProperty $Run -Name Camstead -ErrorAction SilentlyContinue))
Check "Startup apps entry gone" ($null -eq (Get-ItemProperty $Approved -Name Camstead -ErrorAction SilentlyContinue))
Check "notification keys gone" (-not (Test-Path $Aumid) -and -not (Test-Path $Backup))
Check "the app's firewall rules gone" ((Rules $Exe).Count -eq 0)
Check "another program's rule of that name kept" ((Rules $Other).Count -eq 1)
netsh advfirewall firewall delete rule name="Camstead hub" program="$Other" | Out-Null
Remove-Item -Force $Log -ErrorAction SilentlyContinue
Write-Host "== result: $(if ($Fail) { 'FAIL' } else { 'pass' })"
exit $Fail
