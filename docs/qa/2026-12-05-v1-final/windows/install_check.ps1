# On the PC, over SSH (README here; 2026-10-27-desktop-release's check, without
# -Firewall it changes nothing system-wide): the installer as
# a user runs it, silently. It installs for this user, checks the files, the
# Start menu shortcut (its app id and toast activator), the camstead://
# keys, the uninstall entry and that setup asks for no administrator; then
# it plays what the app writes in the user's registry while it's the hub
# (the Run entry, its Startup apps state, the notification keys),
# optionally runs embed_run.ps1 on the installed hub library (-Embed), and
# uninstalls, and checks that all of Camstead's is gone.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File install_check.ps1 -Setup <camstead-...-setup.exe> [-Dir <folder>] [-Embed <data folder>] [-Seconds 60] [-Keep] [-Firewall]
# -Dir    installs there (/DIR=); "{tricky}" in it is a folder name with a
#         space and non-ASCII letters (embed_run.ps1)
# -Embed  embed_run.ps1 with that data folder after the install
# -Keep   installs and checks, leaves it installed (no uninstall)
# -Firewall  the installed camstead.exe --add-firewall-rules (from SSH's
#         administrator token: what the app's elevated copy does after the UAC
#         prompt), the two rules read back, and gone after the uninstall
param(
  [Parameter(Mandatory = $true)][string]$Setup,
  [string]$Dir = "$env:LOCALAPPDATA\Programs\Camstead",
  [string]$Embed = "",
  [int]$Seconds = 60,
  [switch]$Keep,
  [switch]$Firewall
)
$ErrorActionPreference = "Stop"
$Setup = (Resolve-Path $Setup).Path
$Tricky = "data dir Zo$([char]0xEB) $([char]0x6771)$([char]0x4EAC)"
$Dir = $Dir.Replace("{tricky}", $Tricky)
$Exe = "$Dir\camstead.exe"
$Lnk = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Camstead.lnk"
$Uninst = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{9E202336-A95E-4656-808D-472C6CE530A4}_is1"
$Clsid = "HKCU:\Software\Classes\CLSID\{d9f30b07-5a72-4c4c-9904-8b7774912d41}"
$Run = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
$Approved = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
$Aumid = "HKCU:\Software\Classes\AppUserModelId\LightningStudio.Camstead"
$Backup = "HKCU:\Software\Microsoft\Windows\CurrentVersion\PushNotifications\Backup\LightningStudio.Camstead"
$Fail = 0
function Check([string]$What, [bool]$Ok, [string]$Detail = "") {
  $mark = if ($Ok) { "ok  " } else { "FAIL" }
  if (-not $Ok) { $script:Fail = 1 }
  Write-Host "  $mark $What$(if ($Detail) { ": $Detail" })"
}
if (Test-Path -LiteralPath $Dir) { throw "Camstead is already installed in ${Dir}, uninstall it first" }
if (Test-Path $Uninst) { throw "Camstead is installed (its uninstall entry is there), uninstall it first" }

Write-Host "== $(Split-Path -Leaf $Setup) ($([math]::Round((Get-Item $Setup).Length / 1MB, 1)) MB), signature $((Get-AuthenticodeSignature $Setup).Status)"
$Bytes = [IO.File]::ReadAllBytes($Setup)
$Text = [Text.Encoding]::ASCII.GetString($Bytes)
$Level = [regex]::Match($Text, 'requestedExecutionLevel level="([a-zA-Z]+)"').Groups[1].Value
Check "setup's manifest asks for no administrator" ($Level -eq "asInvoker") "requestedExecutionLevel=$Level"

Write-Host "== install (/VERYSILENT, this user)"
$Log = "$env:TEMP\camstead-setup.log"
$P = Start-Process -FilePath $Setup -ArgumentList @("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/LOG=`"$Log`"", "/DIR=`"$Dir`"") -Wait -PassThru
Check "setup exit code" ($P.ExitCode -eq 0) "$($P.ExitCode)"
$Mode = (Select-String -Path $Log -Pattern "Administrative install mode: (\w+)").Matches.Groups[1].Value
Check "per-user install mode" ($Mode -eq "No") "Administrative install mode: $Mode"
foreach ($f in @("camstead.exe", "flutter_windows.dll", "camstead_embed.dll", "data\icudtl.dat", "data\app.so", "LICENSE.txt", "NOTICE.txt", "unins000.exe")) {
  Check "file $f" (Test-Path "$Dir\$f")
}
$Ver = (Get-Item $Exe).VersionInfo
$Files = @(Get-ChildItem -LiteralPath $Dir -Recurse -File)
Write-Host ("  {0} files, {1:n1} MB; longest path {2} characters" -f $Files.Count, (($Files | Measure-Object Length -Sum).Sum / 1MB), (($Files | ForEach-Object { $_.FullName.Length } | Measure-Object -Maximum).Maximum))
Check "camstead.exe version info" ($Ver.CompanyName -eq "Lightning Studio LLC") "$($Ver.ProductName) $($Ver.ProductVersion), $($Ver.CompanyName)"

Check "Start menu shortcut" (Test-Path $Lnk) $Lnk
$Folder = (New-Object -ComObject Shell.Application).Namespace((Split-Path $Lnk))
$Item = $Folder.ParseName((Split-Path -Leaf $Lnk))
# The shell's own link reader (WScript.Shell's TargetPath turns letters
# outside the ANSI code page into "?").
$Target = $Item.GetLink.Path
Check "shortcut target" ($Target -eq $Exe) $Target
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

$Start = (Get-ItemProperty $U.PSPath).InstallLocation
Check "uninstall entry's folder" ($Start.TrimEnd("\") -eq $Dir) $Start
Write-Host "== what the app writes while it's the hub (played here)"
Set-ItemProperty $Run -Name Camstead -Value "`"$Exe`" --hidden"
New-Item -Force $Approved | Out-Null
Set-ItemProperty $Approved -Name Camstead -Value ([byte[]](2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0)) -Type Binary
New-Item -Force $Aumid | Out-Null
Set-ItemProperty $Aumid -Name DisplayName -Value "Camstead"
New-Item -Force $Backup | Out-Null
Set-ItemProperty $Backup -Name appType -Value "app:desktop"

if ($Embed) {
  & powershell -NoProfile -ExecutionPolicy Bypass -File "$PSScriptRoot\embed_run.ps1" -Dll "$Dir\camstead_embed.dll" -DataDir $Embed -Seconds $Seconds
  Check "embed_run.ps1" ($LASTEXITCODE -eq 0) "exit $LASTEXITCODE"
}
if ($Firewall) {
  # What the app's elevated copy does after the UAC prompt (firewall_rules.h),
  # run here from SSH's administrator token (no prompt): the installed
  # camstead.exe adds its rules, they're read back, the uninstaller must
  # remove them (camstead.iss: netsh by name and program).
  $Before = @(Get-NetFirewallRule -DisplayName "Camstead hub" -ErrorAction SilentlyContinue).Count
  Check "no Camstead hub rules before" ($Before -eq 0) "$Before"
  $Elevated = Start-Process -FilePath "$Dir\camstead.exe" -ArgumentList @("--add-firewall-rules", "8443", "8555") -Wait -PassThru
  Check "camstead.exe --add-firewall-rules exit 0" ($Elevated.ExitCode -eq 0) "exit $($Elevated.ExitCode)"
  $Rules = @(Get-NetFirewallRule -DisplayName "Camstead hub" -ErrorAction SilentlyContinue)
  Check "two rules" ($Rules.Count -eq 2) "$($Rules.Count)"
  foreach ($R in $Rules) {
    $P = $R | Get-NetFirewallPortFilter
    $A = $R | Get-NetFirewallApplicationFilter
    $Line = "{0} {1} {2} {3} {4} port {5}, profile {6}, group {7}, program {8}" -f $R.DisplayName, $R.Direction, $R.Action, $R.Enabled, $P.Protocol, $P.LocalPort, $R.Profile, $R.Group, $A.Program
    Write-Host "  rule: $Line"
    Check "rule $($P.Protocol)" ($R.Direction -eq "Inbound" -and $R.Action -eq "Allow" -and "$($R.Profile)" -eq "Private" -and $A.Program -eq "$Dir\camstead.exe" -and (($P.Protocol -eq "TCP" -and $P.LocalPort -eq "8443") -or ($P.Protocol -eq "UDP" -and $P.LocalPort -eq "8555"))) $Line
  }
  $Again = Start-Process -FilePath "$Dir\camstead.exe" -ArgumentList @("--add-firewall-rules", "8443", "8555") -Wait -PassThru
  $Count = @(Get-NetFirewallRule -DisplayName "Camstead hub" -ErrorAction SilentlyContinue).Count
  Check "a second time replaces them" ($Again.ExitCode -eq 0 -and $Count -eq 2) "exit $($Again.ExitCode), $Count rules"
}
 if ($Keep) { Write-Host "== kept installed; result: $(if ($Fail) { 'FAIL' } else { 'pass' })"; exit $Fail }
Write-Host "== uninstall (/VERYSILENT)"
$UninstLog = "$env:TEMP\camstead-uninstall.log"
Remove-Item -Force $UninstLog -ErrorAction SilentlyContinue
if ($Firewall) {
  # Another copy's rule of the same name (a decoy program path): the
  # uninstaller must leave it. Removed by its own id at the end.
  $Decoy = New-NetFirewallRule -DisplayName "Camstead hub" -Direction Inbound -Action Allow -Profile Private -Protocol TCP -LocalPort 8443 -Program "$env:TEMP\other copy\camstead.exe" -Description "install_check.ps1 decoy"
  # Every process started during the uninstall (WMI, the SSH session is
  # elevated): no netsh, the app's own --remove-firewall-rules.
  Register-CimIndicationEvent -ClassName Win32_ProcessStartTrace -SourceIdentifier CamsteadUninstallTrace
}
Start-Process -FilePath "$Dir\unins000.exe" -ArgumentList @("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/LOG=`"$UninstLog`"") -Wait
# The uninstaller runs from a copy in %TEMP%; wait for it to finish.
for ($i = 0; $i -lt 60 -and (Test-Path $Dir); $i++) { Start-Sleep 1 }
if ($Firewall) {
  Start-Sleep 2
  $Started = @(Get-Event -SourceIdentifier CamsteadUninstallTrace -ErrorAction SilentlyContinue | ForEach-Object { $_.SourceEventArgs.NewEvent.ProcessName })
  Unregister-Event -SourceIdentifier CamsteadUninstallTrace
  Get-Event -SourceIdentifier CamsteadUninstallTrace -ErrorAction SilentlyContinue | Remove-Event
  Write-Host "  started during the uninstall: $(($Started | Sort-Object -Unique) -join ', ')"
  Check "no netsh during the uninstall" (-not ($Started -contains "netsh.exe")) "$(@($Started | Where-Object { $_ -eq 'netsh.exe' }).Count) netsh"
  Check "camstead.exe ran (--remove-firewall-rules)" ($Started -contains "camstead.exe")
  Select-String -Path $UninstLog -Pattern "Firewall:" -ErrorAction SilentlyContinue | ForEach-Object { Write-Host "  uninstall log: $($_.Line)" }
  $DecoyLeft = @(Get-NetFirewallRule -Name $Decoy.Name -ErrorAction SilentlyContinue).Count
  Check "another copy's rule kept" ($DecoyLeft -eq 1)
  Remove-NetFirewallRule -Name $Decoy.Name -ErrorAction SilentlyContinue
}
Check "install folder gone" (-not (Test-Path -LiteralPath $Dir))
Check "shortcut gone" (-not (Test-Path $Lnk))
Check "camstead:// keys gone" (-not (Test-Path "HKCU:\Software\Classes\camstead"))
Check "toast activator gone" (-not (Test-Path $Clsid))
Check "uninstall entry gone" (-not (Test-Path $Uninst))
Check "Run entry gone" ($null -eq (Get-ItemProperty $Run -Name Camstead -ErrorAction SilentlyContinue))
Check "Startup apps entry gone" ($null -eq (Get-ItemProperty $Approved -Name Camstead -ErrorAction SilentlyContinue))
Check "notification keys gone" (-not (Test-Path $Aumid) -and -not (Test-Path $Backup))
if ($Firewall) {
  $Left = @(Get-NetFirewallRule -DisplayName "Camstead hub" -ErrorAction SilentlyContinue).Count
  Check "firewall rules gone (the uninstaller; the decoy removed here)" ($Left -eq 0) "$Left left"
}
# The user's data stays (by design: camstead.iss); listed, never removed here.
foreach ($Kept in @("$env:LOCALAPPDATA\Camstead App", "$env:APPDATA\Lightning Studio LLC")) {
  Write-Host "  kept by design: $Kept $(if (Test-Path -LiteralPath $Kept) { 'exists' } else { 'absent' })"
}
Remove-Item -Force $Log -ErrorAction SilentlyContinue
Write-Host "== result: $(if ($Fail) { 'FAIL' } else { 'pass' })"
exit $Fail
