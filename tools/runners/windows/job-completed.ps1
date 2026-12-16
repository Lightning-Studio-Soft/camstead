# The self-hosted Windows runner's job-completed hook (ACTIONS_RUNNER_HOOK_JOB_COMPLETED in its
# .env; a copy lives beside the runner): empties the job's checkout and temp folder.
$work = Split-Path -Parent $env:RUNNER_WORKSPACE
$ws = $env:GITHUB_WORKSPACE
if ($work -and $ws -and $ws.StartsWith("$work\", [System.StringComparison]::OrdinalIgnoreCase)) {
  Get-ChildItem -LiteralPath $ws -Force -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
  "cleaned $ws"
} else { "not cleaning unexpected workspace '$ws'" }
if ($env:RUNNER_TEMP) { Get-ChildItem -LiteralPath $env:RUNNER_TEMP -Force -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue }
exit 0
