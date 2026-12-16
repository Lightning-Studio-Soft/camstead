# PowerShell 7 (portable, in the runner's folder; no installer, no admin) so the runner's default
# shell is pwsh, as on GitHub's Windows runners. runner.cmd puts it first on PATH.
param([string]$Version = "7.7.0", [string]$Sha256 = "7c74e03b20a75b59715847439d046a6214b1863ee79b187872980f139bb4a05f")
$ErrorActionPreference = 'Stop'
$R = Join-Path $env:USERPROFILE 'camstead-runner'
if (Test-Path "$R\pwsh\pwsh.exe") { "pwsh already there: $(& "$R\pwsh\pwsh.exe" -NoProfile -Command '$PSVersionTable.PSVersion.ToString()')"; exit 0 }
$zip = Join-Path $env:TEMP "PowerShell-$Version-win-x64.zip"
Invoke-WebRequest -UseBasicParsing -Uri "https://github.com/PowerShell/PowerShell/releases/download/v$Version/PowerShell-$Version-win-x64.zip" -OutFile $zip
$got = (Get-FileHash -Algorithm SHA256 $zip).Hash.ToLower()
if ($got -ne $Sha256) { Remove-Item $zip; throw "PowerShell zip sha256 mismatch: $got" }
Expand-Archive -Path $zip -DestinationPath "$R\pwsh" -Force
Remove-Item $zip
"pwsh $(& "$R\pwsh\pwsh.exe" -NoProfile -Command '$PSVersionTable.PSVersion.ToString()') in $R\pwsh"
