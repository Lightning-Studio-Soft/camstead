# Start the camstead-windows GitHub Actions runner in the background, as this user,
# with no window and no admin rights; it keeps running after the ssh session ends.
# Stop it with stop-runner.ps1. (agent-notes/cloud-and-release.md "Self-hosted runners")
$R = Join-Path $env:USERPROFILE 'camstead-runner'
$running = Get-Process -Name Runner.Listener -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$R\*" }
if ($running) { "already running (pid $($running.Id -join ','))"; exit 0 }
$os = Get-CimInstance Win32_OperatingSystem
$freeGB = [math]::Round($os.FreePhysicalMemory / 1MB, 1)
$diskGB = [math]::Round((Get-PSDrive C).Free / 1GB)
"free memory $freeGB GB, free disk C: $diskGB GB"
if ($freeGB -lt 8) { "not starting: less than 8 GB of free memory"; exit 1 }
if ($diskGB -lt 16) { "not starting: less than 16 GB free on C:"; exit 1 }
Remove-Item -LiteralPath "$R\_diag\run-console.log" -ErrorAction SilentlyContinue
# Win32_Process.Create starts it outside the ssh session's job object, hidden.
$cmd = "cmd.exe /c `"$R\runner.cmd`""
$res = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = $cmd; CurrentDirectory = $R }
if ($res.ReturnValue -ne 0) { "start failed: $($res.ReturnValue)"; exit 1 }
for ($i = 0; $i -lt 90; $i++) {
  Start-Sleep -Seconds 2
  $log = Get-Content -LiteralPath "$R\_diag\run-console.log" -Raw -ErrorAction SilentlyContinue
  if ($log -and $log.Contains("Listening for Jobs")) { "started: listening for jobs"; exit 0 }
}
"started, but not listening yet: see $R\_diag\run-console.log"; exit 1
