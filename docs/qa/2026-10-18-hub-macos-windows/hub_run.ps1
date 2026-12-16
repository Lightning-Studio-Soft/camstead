# The hub on Windows for real, in the foreground (README here). Runs on the
# PC from the port folder, next to target\release\camstead-hub.exe:
#   powershell -NoProfile -ExecutionPolicy Bypass -File hub_run.ps1 <camera host> [seconds]
# Windows PowerShell 5.1, the curl.exe and tar.exe Windows ships, and Google
# Chrome; nothing installed.
#
# The camera's login comes on stdin, two lines (run.sh sends them): the
# user (empty: admin) and the password (empty: a reset camera's factory
# login). Its request body goes through a file that is deleted at once.
#
# A fresh hub (data in .\qa\data, --no-cloud) is paired with
# `camstead-hub pair` and POST /v1/pair, adds the Reolink with that login,
# waits for it online, takes a snapshot, keeps a headless Chrome
# viewer on the hub console's `?soak=sub` for 15 s (frames counted by the
# browser), records about <seconds> of sub (10), downloads the clip and
# removes the camera. Every call goes to 127.0.0.1, so no firewall rule is
# needed. The hub is stopped with Stop-Process (TerminateProcess, like the
# QA scripts' kill on Linux): Ctrl+Break is tests/shutdown.rs's. The
# snapshot and the clip show a real home: the caller copies them to a
# private/ folder and deletes .\qa.
param(
    [Parameter(Mandatory = $true)][string]$Camera,
    [int]$Seconds = 10
)
$CamUser = 'admin'
$CamPass = ''
if ([Console]::IsInputRedirected) {
    $line = [Console]::In.ReadLine()
    if ($line) { $CamUser = $line }
    $line = [Console]::In.ReadLine()
    if ($null -ne $line) { $CamPass = $line }
}
$Dir = Split-Path -Parent $MyInvocation.MyCommand.Path
$Bin = Join-Path $Dir 'target\release\camstead-hub.exe'
$Qa = Join-Path $Dir 'qa'
$Data = Join-Path $Qa 'data'
$Out = Join-Path $Qa 'out'
$Chrome = 'C:\Program Files\Google\Chrome\Application\chrome.exe'
$Api = 'https://127.0.0.1:8443'
$Dev = '127.0.0.1:8181'
if (Test-Path $Qa) { Remove-Item -Recurse -Force $Qa }
New-Item -ItemType Directory -Force -Path $Data, $Out | Out-Null
$Run = Join-Path $Out 'run.txt'
function Say([string]$text) { Add-Content -Path $Run -Value $text; Write-Output $text }
function Fail([string]$text) { Say "FAILED: $text"; Stop-All; exit 1 }
$script:owner = ''
$script:cam = ''
$script:hub = $null
function Hub([string]$method, [string]$path, [string]$json) {
    $a = @('-ksS', '-X', $method, "$Api$path", '-H', "Authorization: Bearer $script:owner", '-H', 'content-type: application/json')
    if ($json) {
        # PowerShell 5.1 strips quotes from native arguments: bodies go through a file.
        $body = Join-Path $Out 'body.json'
        [IO.File]::WriteAllText($body, $json)
        $a += @('--data-binary', "@$body")
    }
    $text = & curl.exe @a
    if ($json) { Remove-Item -Force $body }
    if ($text) { try { return ($text | ConvertFrom-Json) } catch { return $text } }
}
function Stop-All {
    if ($script:cam) { Hub DELETE "/v1/cameras/$script:cam" | Out-Null; $script:cam = '' }
    if ($script:hub -and -not $script:hub.HasExited) { Stop-Process -Id $script:hub.Id -Force }
}

$os = Get-CimInstance Win32_OperatingSystem
Say "machine: $($os.Caption) $($os.Version) $env:PROCESSOR_ARCHITECTURE"
Say "hub: $(& $Bin --version)"
Say "default data dir: $((& $Bin --help | Select-String -Pattern 'default: ([^\]]*AppData[^\]]*)').Matches[0].Groups[1].Value)"

$log = Join-Path $Out 'hub.log'
$err = Join-Path $Out 'hub.err.log'
$script:hub = Start-Process -FilePath $Bin -ArgumentList @('--data-dir', $Data, '--no-cloud', '--dev-http', $Dev, 'run') `
    -RedirectStandardOutput $log -RedirectStandardError $err -NoNewWindow -PassThru
$up = $false
for ($i = 0; $i -lt 60; $i++) {
    & curl.exe -ksS -o NUL "$Api/v1/hub" 2> $null
    if ($LASTEXITCODE -eq 0) { $up = $true; break }
    Start-Sleep -Milliseconds 500
}
if (-not $up) { Fail 'the API never answered' }
$info = & curl.exe -ksS "$Api/v1/hub" | ConvertFrom-Json
Say "api: name $($info.name), lan $($info.lanAddresses -join ', ')"

$link = (& $Bin --data-dir $Data pair 2> $null | Select-String -Pattern 'camstead://pair\?\S*').Matches[0].Value
if (-not $link) { Fail 'no pairing link' }
$code = [regex]::Match($link, '[?&]c=([^&]*)').Groups[1].Value
$pair = Hub POST '/v1/pair' (@{ code = $code; deviceName = 'Port check (Windows)'; platform = 'desktop' } | ConvertTo-Json -Compress)
$script:owner = $pair.token
if (-not $script:owner) { Fail "pairing failed: $pair" }
Say "paired: role $((Hub GET '/v1/devices').devices[0].role)"

$add = @{ brand = 'reolink'; host = $Camera; username = $CamUser; password = $CamPass; name = 'Port check' } | ConvertTo-Json -Compress
$r = Hub POST '/v1/cameras' $add
$script:cam = $r.id
if (-not $script:cam) { Fail "no camera: $r" }
$status = ''
for ($i = 0; $i -lt 120; $i++) {
    $status = (Hub GET "/v1/cameras/$script:cam").status
    if ($status -eq 'online') { break }
    Start-Sleep -Milliseconds 500
}
Say "camera: $((Hub GET "/v1/cameras/$script:cam").model), status $status"
if ($status -ne 'online') { Fail 'the camera never came online' }

Start-Sleep -Seconds 2
$snap = Join-Path $Out 'snapshot.jpg'
$http = & curl.exe -ksS -o $snap -w '%{http_code} %{content_type} %{size_download}' "$Api/v1/cameras/$script:cam/snapshot?stream=sub" -H "Authorization: Bearer $script:owner"
Say "snapshot: $http"

if (Test-Path $Chrome) {
    $chromeProfile = Join-Path $Qa 'chrome'
    $viewer = Start-Process -FilePath $Chrome -PassThru -ArgumentList @('--headless=new', "--user-data-dir=$chromeProfile", '--no-first-run',
        '--autoplay-policy=no-user-gesture-required', "http://$Dev/?soak=sub&seconds=15")
    for ($i = 0; $i -lt 60; $i++) {
        if (Select-String -Path $log -SimpleMatch '"soak":"sub","done":true' -Quiet) { break }
        Start-Sleep -Seconds 1
    }
    & taskkill.exe /F /T /PID $viewer.Id 2>&1 | Out-Null
    # The log colours field names: strip the escapes first.
    $plain = (Get-Content -Path $log) -replace "$([char]27)\[[0-9;]*m", ''
    $last = $plain | Select-String -Pattern 'report=(\{"soak":"sub","second":[^}]*\})' | Select-Object -Last 1
    if ($last) { Say "live (headless Chrome, WebRTC): $($last.Matches[0].Groups[1].Value)" } else { Say 'live: no report' }
} else {
    Say 'live: no Google Chrome, skipped'
}

Start-Sleep -Seconds 2
$rec = Hub POST "/v1/cameras/$script:cam/recording" '{"stream":"sub"}'
# A ManualRecording: the clip is its `clip`.
$clip = $rec.clip.id
if (-not $clip) { Fail "no recording: $rec" }
for ($i = 0; $i -lt 100; $i++) {
    if ((Hub GET "/v1/cameras/$script:cam/recording").clip.capturing -eq $true) { break }
    Start-Sleep -Milliseconds 100
}
Start-Sleep -Seconds $Seconds
$done = Hub DELETE "/v1/cameras/$script:cam/recording/$clip"
if ($done.clip) { $done = $done.clip }
Say "recording: durationMs $($done.durationMs), sizeBytes $($done.sizeBytes)"
$mp4 = Join-Path $Out 'clip.mp4'
$http = & curl.exe -ksS -o $mp4 -w '%{http_code} %{content_type} %{size_download}' "$Api/v1/clips/$clip" -H "Authorization: Bearer $script:owner"
Say "clip download: $http"

Hub DELETE "/v1/cameras/$script:cam" | Out-Null
$script:cam = ''
Stop-Process -Id $script:hub.Id -Force
$script:hub.WaitForExit(10000) | Out-Null
Say "stopped: exited $($script:hub.HasExited)"
foreach ($f in @('hub.db', 'identity.pk8', 'tls\key.pem')) {
    $acl = Get-Acl (Join-Path $Data $f)
    $who = ($acl.Access | ForEach-Object { "$($_.IdentityReference):$($_.FileSystemRights)" }) -join ', '
    Say "owner-only $($f -replace '\\', '/'): protected $($acl.AreAccessRulesProtected), $who"
}
$rules = & netsh.exe advfirewall firewall show rule name=all verbose | Select-String -SimpleMatch 'camstead-hub'
Say "firewall rules naming camstead-hub: $(@($rules).Count)"
exit 0
