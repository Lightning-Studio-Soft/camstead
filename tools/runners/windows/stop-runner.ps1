# Stop the camstead-windows runner started by start-runner.ps1.
# Refuses while a job runs unless -Force (a stopped job fails on GitHub).
# The runner has no clean stop here, so it is killed; its GitHub session lingers, and the next
# start-runner.ps1 waits up to about two minutes before it listens again.
param([switch]$Force)
$R = Join-Path $env:USERPROFILE 'camstead-runner'
function Get-RunnerProcs { @(Get-Process -Name Runner.Worker, Runner.Listener -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$R\*" }) }
$worker = Get-Process -Name Runner.Worker -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$R\*" }
if ($worker -and -not $Force) { "a job is running (Runner.Worker pid $($worker.Id -join ',')); wait, or pass -Force"; exit 1 }
$procs = Get-RunnerProcs
if ($procs) { $procs | Stop-Process -Force; Start-Sleep -Seconds 2 }
# The cmd.exe running runner.cmd, if it is still there.
Get-CimInstance Win32_Process -Filter "Name = 'cmd.exe'" | Where-Object { $_.CommandLine -like "*camstead-runner\runner.cmd*" } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
if (Get-RunnerProcs) { "still running"; exit 1 }
if ($procs) { "stopped" } else { "not running" }
