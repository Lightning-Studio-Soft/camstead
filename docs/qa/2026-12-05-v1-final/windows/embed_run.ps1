# On the PC: the hub inside the desktop app, without the app's window. The
# app has no hub-only switch (its --hidden keeps the window hidden only once
# Settings has made it the hub), so this loads the installed app's own
# camstead_embed.dll the way the app does (LoadLibraryW on its full path,
# then the C functions with UTF-8 JSON) and starts it in home mode on the
# computer's ports (8443, 8555), as the app's "This computer" does.
#
# It prints what start answered (hub id, LAN addresses), pairs one device as
# the owner over loopback (pair_link's code, POST /v1/pair), asks /v1/hub,
# waits -Seconds for requests from other machines (this file's README: the
# LAN check from the Linux machine), stops the hub, and checks that the port
# is free again and what the data folder holds and who may read it.
# The cloud URL points at a closed loopback port: nothing goes to the
# service. Secret values (the key, the pairing code, the device token) are
# never printed. The process ends at the end; nothing stays running.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File embed_run.ps1 -DataDir <folder> [-Dll <camstead_embed.dll>] [-Seconds 60]
param(
  [string]$Dll = "$env:LOCALAPPDATA\Programs\Camstead\camstead_embed.dll",
  [Parameter(Mandatory = $true)][string]$DataDir,
  [int]$Seconds = 60
)
$ErrorActionPreference = "Stop"
# "{tricky}" in a path: a folder name with a space and non-ASCII letters
# (Zo\u00eb, \u6771\u4eac), made here so no shell between has to carry them.
$Tricky = "data dir Zo$([char]0xEB) $([char]0x6771)$([char]0x4EAC)"
$Dll = $Dll.Replace("{tricky}", $Tricky)
$DataDir = $DataDir.Replace("{tricky}", $Tricky)
$Fail = 0
function Check([string]$What, [bool]$Ok, [string]$Detail = "") {
  $mark = if ($Ok) { "ok  " } else { "FAIL" }
  if (-not $Ok) { $script:Fail = 1 }
  Write-Host "  $mark $What$(if ($Detail) { ": $Detail" })"
}
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class CamsteadEmbed {
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
  public static extern IntPtr LoadLibraryW(string path);
  [DllImport("camstead_embed.dll", CallingConvention = CallingConvention.Cdecl)]
  static extern IntPtr camstead_hub_start(byte[] config);
  [DllImport("camstead_embed.dll", CallingConvention = CallingConvention.Cdecl)]
  static extern IntPtr camstead_hub_pair_link();
  [DllImport("camstead_embed.dll", CallingConvention = CallingConvention.Cdecl)]
  static extern void camstead_hub_stop();
  [DllImport("camstead_embed.dll", CallingConvention = CallingConvention.Cdecl)]
  static extern void camstead_hub_free(IntPtr s);
  static string Take(IntPtr p) {
    if (p == IntPtr.Zero) return null;
    int n = 0;
    while (Marshal.ReadByte(p, n) != 0) n++;
    byte[] b = new byte[n];
    Marshal.Copy(p, b, 0, n);
    camstead_hub_free(p);
    return Encoding.UTF8.GetString(b);
  }
  static byte[] Utf8z(string s) {
    byte[] b = Encoding.UTF8.GetBytes(s);
    Array.Resize(ref b, b.Length + 1);
    return b;
  }
  public static string Start(string json) { return Take(camstead_hub_start(Utf8z(json))); }
  public static string PairLink() { return Take(camstead_hub_pair_link()); }
  public static void Stop() { camstead_hub_stop(); }
}
"@
# Answers without trusting the hub's self-signed certificate (the app pins
# its fingerprint instead).
function Hub([string]$Method, [string]$Path, [string]$Body = "", [string]$Token = "") {
  $CurlArgs = @("-sk", "--max-time", "10", "-X", $Method, "-w", "\n%{http_code}", "https://127.0.0.1:8443$Path")
  # PowerShell 5.1 drops the quotes inside a native command's arguments: the body goes by file.
  if ($Body) {
    $BodyFile = [IO.Path]::GetTempFileName()
    [IO.File]::WriteAllText($BodyFile, $Body, [Text.UTF8Encoding]::new($false))
    $CurlArgs += @("-H", "content-type: application/json", "--data-binary", "@$BodyFile")
  }
  if ($Token) { $CurlArgs += @("-H", "authorization: Bearer $Token") }
  $Lines = @(& curl.exe @CurlArgs)
  if ($Body) { Remove-Item -Force $BodyFile }
  return @{ Status = $Lines[-1]; Body = ($Lines[0..($Lines.Count - 2)] -join "`n") }
}

Write-Host "== $Dll"
Check "the library is there" (Test-Path -LiteralPath $Dll)
$Handle = [CamsteadEmbed]::LoadLibraryW($Dll)
Check "LoadLibraryW" ($Handle -ne [IntPtr]::Zero) "error $([Runtime.InteropServices.Marshal]::GetLastWin32Error())"
if ($Fail) { exit 1 }
$Free = @(Get-NetTCPConnection -LocalPort 8443 -State Listen -ErrorAction SilentlyContinue).Count -eq 0
Check "port 8443 free before" $Free
if (-not $Free) { exit 1 }

$KeyBytes = New-Object byte[] 32
[Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($KeyBytes)
$Key = [Convert]::ToBase64String($KeyBytes).TrimEnd("=").Replace("+", "-").Replace("/", "_")
$Config = @{ dataDir = $DataDir; apiPort = 8443; udpPort = 8555; home = $true; cloudUrl = "http://127.0.0.1:9"; secretKey = $Key } | ConvertTo-Json -Compress
Write-Host "== start (home mode) in $DataDir"
$T0 = Get-Date
$Raw = [CamsteadEmbed]::Start($Config) | ConvertFrom-Json
$Answer = $Raw.value
try {
  Check "started" ($Raw.ok -and $Answer.hubId) ("{0:n1} s, hub {1}, sealed {2}, lan {3}" -f ((Get-Date) - $T0).TotalSeconds, $Answer.hubId, $Answer.sealed, ($Answer.lan -join ","))
  if (-not $Answer.hubId) { Write-Host "  error: $($Raw.error)"; exit 1 }
  $Hub = Hub GET "/v1/hub"
  Check "GET /v1/hub over loopback" ($Hub.Status -eq "200") $Hub.Status
  $LinkAnswer = [CamsteadEmbed]::PairLink() | ConvertFrom-Json
  if (-not $LinkAnswer.ok) { Check "pair link" $false $LinkAnswer.error } else {
    $Link = [string]$LinkAnswer.value
    $Code = [regex]::Match($Link, '[?&]c=([^&]+)').Groups[1].Value
    $A = [regex]::Match($Link, '[?&]a=([^&]+)').Groups[1].Value
    Check "pair link" ([bool]$Code) "a=$([uri]::UnescapeDataString($A))"
    $Pair = Hub POST "/v1/pair" (@{ code = [uri]::UnescapeDataString($Code); deviceName = "v1 check (Windows)"; platform = "desktop" } | ConvertTo-Json -Compress)
    $Paired = if ($Pair.Status -eq "200") { $Pair.Body | ConvertFrom-Json } else { $null }
    Check "POST /v1/pair" ($Pair.Status -eq "200") "$($Pair.Status), role $($Paired.role)"
    if ($Paired.token) {
      $Cams = Hub GET "/v1/cameras" "" $Paired.token
      Check "GET /v1/cameras with the device token" ($Cams.Status -eq "200") $Cams.Status
    }
  }
  Write-Host "== listening for $Seconds s ($(Get-Date -Format s))"
  Get-NetTCPConnection -LocalPort 8443 -State Listen | ForEach-Object { Write-Host "  listen $($_.LocalAddress):$($_.LocalPort)" }
  Start-Sleep -Seconds $Seconds
} finally {
  [CamsteadEmbed]::Stop()
  Write-Host "== stopped ($(Get-Date -Format s))"
}
Start-Sleep -Seconds 1
Check "port 8443 free after stop" (@(Get-NetTCPConnection -LocalPort 8443 -State Listen -ErrorAction SilentlyContinue).Count -eq 0)
Write-Host "== $DataDir"
Get-ChildItem -LiteralPath $DataDir -Recurse -Force | ForEach-Object { Write-Host ("  {0} {1}" -f $_.FullName.Substring($DataDir.Length), $(if ($_.PSIsContainer) { "<dir>" } else { $_.Length })) }
foreach ($f in @("hub.db", "identity.pk8")) {
  $p = Join-Path $DataDir $f
  if (Test-Path -LiteralPath $p) {
    $Acl = Get-Acl -LiteralPath $p
    Write-Host "  $f access: protected=$($Acl.AreAccessRulesProtected); $(($Acl.Access | ForEach-Object { "$($_.IdentityReference) $($_.FileSystemRights)" }) -join '; ')"
  }
}
Write-Host "== result: $(if ($Fail) { 'FAIL' } else { 'pass' })"
exit $Fail
