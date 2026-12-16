# On the PC, in the session of whoever is at it (an SSH session has no screen):
# walk.cmd (README here) runs it through a one-off scheduled task with an
# interactive token. It runs one integration journey on the Windows desktop
# app in its real window (flutter test -d windows), saves the app's window
# (never the rest of the screen: PrintWindow on its own window) at each
# CAMSTEAD_SHOT line into <Root>\out\walk\<Name>\, and at the end makes
# sure no camstead.exe from this build is left and lists the Credential
# Manager's Camstead entries before and after (removing any the run left).
#
#   powershell -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File walk.ps1 -Name <name> -Test integration_test\<x>_test.dart [-Defines "A=1,B=2"] [-MinFreeGB 16] [-Fake]
param(
  [string]$Root = "$env:USERPROFILE\camstead-v1",
  [string]$Tools = "$env:USERPROFILE\camstead-app-release",
  [Parameter(Mandatory = $true)][string]$Name,
  [Parameter(Mandatory = $true)][string]$Test,
  [string]$Defines = "",
  [int]$MinFreeGB = 16,
  # -Fake: <Root>\fakes\fake_onvif_camera.exe (the hub's tests' fake ONVIF
  # camera) on loopback only (no firewall alert), for
  # CAMERA_HOST=127.0.0.1:18145; stopped by its PID at the end.
  [switch]$Fake
)
$ErrorActionPreference = "Stop"
$App = "$Root\src\app"
$Out = "$Root\out\walk\$Name"
if (Test-Path $Out) { Remove-Item -Recurse -Force $Out }
New-Item -ItemType Directory -Force $Out | Out-Null
$Log = "$Out\run.log"
function Say([string]$Line) { Add-Content -Encoding utf8 $Log $Line }
$Free = [math]::Round((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1MB, 1)
if ($Free -lt $MinFreeGB) { Say "== not started: $Free GB free"; Set-Content "$Out\exit.txt" "memory"; exit 1 }
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @"
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
public static class WindowShot {
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  // Real pixels: without it a scaled display (150 %, 200 %) gives the
  // window's size in logical pixels and the shot keeps only its top left.
  static WindowShot() { SetProcessDPIAware(); }
  public static string Save(IntPtr h, string path) {
    if (h == IntPtr.Zero) return "no window";
    if (!IsWindowVisible(h)) return "window hidden";
    RECT r; GetWindowRect(h, out r);
    int w = r.Right - r.Left, ht = r.Bottom - r.Top;
    if (w <= 0 || ht <= 0) return "empty window";
    using (var bmp = new Bitmap(w, ht)) {
      using (var g = Graphics.FromImage(bmp)) {
        IntPtr dc = g.GetHdc();
        bool ok = PrintWindow(h, dc, 2);
        g.ReleaseHdc(dc);
        if (!ok) return "PrintWindow failed";
      }
      bmp.Save(path, ImageFormat.Png);
    }
    return "saved " + w + "x" + ht;
  }
}
"@
function Creds { @(cmdkey /list | Select-String -Pattern 'Target:.*(camstead|Camstead)' | ForEach-Object { $_.Line.Trim() }) }
$CredsBefore = Creds
Say "== ${Name}: $Test ($Free GB free, $(Get-Date -Format s)); Credential Manager before: $($CredsBefore.Count)"
$env:PUB_CACHE = "$Tools\pub-cache"
$env:FLUTTER_SUPPRESS_ANALYTICS = "true"
# The SDK's folder was made over SSH (an administrator's token), so git in the
# console user's session calls it "dubious ownership" and flutter.bat can't read
# its engine version. Trusted for this process only (command scope).
$env:GIT_CONFIG_COUNT = "1"
$env:GIT_CONFIG_KEY_0 = "safe.directory"
$env:GIT_CONFIG_VALUE_0 = "*"
$env:PATH = "$Tools\flutter\bin;$Tools\nasm;C:\Program Files\Git\cmd;$env:PATH"
$FakeProc = $null
if ($Fake) {
  $FakeProc = Start-Process -FilePath "$Root\fakes\fake_onvif_camera.exe" -ArgumentList @("127.0.0.1:18145", "--events", "10") -WindowStyle Hidden -PassThru -RedirectStandardOutput "$Out\fake.log" -RedirectStandardError "$Out\fake.err"
  Start-Sleep 2
  Say "== fake camera PID $($FakeProc.Id): $(Get-Content "$Out\fake.log" -TotalCount 1)"
}
$DefineArgs = @($Defines -split "," | Where-Object { $_ } | ForEach-Object { "--dart-define=$_" })
$Psi = New-Object System.Diagnostics.ProcessStartInfo
$Psi.FileName = "cmd.exe"
$Psi.Arguments = "/c `"`"$Tools\flutter\bin\flutter.bat`" test $Test -d windows $($DefineArgs -join ' ') 2>&1`""
$Psi.WorkingDirectory = $App
$Psi.UseShellExecute = $false
$Psi.RedirectStandardOutput = $true
$Psi.CreateNoWindow = $true
$P = [System.Diagnostics.Process]::Start($Psi)
$Debug = "$App\build\windows\x64\runner\Debug\camstead.exe"
while (($Line = $P.StandardOutput.ReadLine()) -ne $null) {
  Say $Line
  if ($Line -match 'CAMSTEAD_SHOT (\S+)') {
    $Shot = $Matches[1]
    $Win = Get-Process camstead -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Debug -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
    $File = $Shot -replace '[^A-Za-z0-9_.-]', '_'
    $Result = try { if ($Win) { [WindowShot]::Save($Win.MainWindowHandle, "$Out\$File.png") } else { "no app window" } } catch { "failed: $_" }
    Say "== shot $Shot`: $Result"
  }
}
$P.WaitForExit()
$Code = $P.ExitCode
Say "== flutter exit $Code ($(Get-Date -Format s))"
# Nothing of this run stays: its own build's app only, by PID.
Get-Process camstead -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Debug } | ForEach-Object { Say "== stopping left app PID $($_.Id)"; Stop-Process -Id $_.Id -Force }
if ($FakeProc) { Stop-Process -Id $FakeProc.Id -Force -ErrorAction SilentlyContinue; Say "== fake camera stopped" }
$CredsAfter = Creds
foreach ($c in $CredsAfter) {
  if ($CredsBefore -notcontains $c) {
    $Target = ($c -replace '^Target:\s*', '' -replace '^LegacyGeneric:target=', '')
    Say "== Credential Manager entry left by the run, removed: $Target"
    cmdkey /delete:$Target | Out-Null
  }
}
Say "== Credential Manager after: $(@(Creds).Count)"
Set-Content "$Out\exit.txt" "$Code"
exit $Code
