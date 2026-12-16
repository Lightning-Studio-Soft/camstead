# The hub on Windows for real, in the foreground (README here). Runs on the
# PC from the port folder, next to target\release\camstead-hub.exe, or from
# any folder with -Bin (the release archive's exe):
#   powershell -NoProfile -ExecutionPolicy Bypass -File hub_run.ps1 <camera host> [-Seconds 10] [-Watch 60] [-Bin <exe>] [-Short] [-NoCamera]
# Windows PowerShell 5.1, the curl.exe and tar.exe Windows ships, and Google
# Chrome; nothing installed.
#
# docs/qa/2026-10-18-hub-macos-windows/hub_run.ps1 with, on 2026-11-18:
# the soak report's `camera` field (the console has sent it since
# 2026-10-26, so the old pattern never matched), a refused login stops the
# run at once (the camera locks logins after 10 failures), the HD main
# stream (a snapshot and 10 s of live view), a watch while connected that
# lists the events that arrive, and -Bin / -Short for the release archive.
#
# The camera's login comes on stdin, two lines (run.sh sends them): the
# user and the password. Its request body goes through a file that is
# deleted at once.
#
# A fresh hub (data in .\qa\data, --no-cloud) is paired with
# `camstead-hub pair` and POST /v1/pair, adds the Reolink with that login,
# waits for it online, takes a sub and a main snapshot, keeps a headless
# Chrome viewer on the hub console's `?soak=sub` for 15 s and `?soak=main`
# for 10 s (frames counted by the browser), records about <seconds> of sub,
# downloads the clip, waits <watch> s with the camera connected (the API
# on the LAN can be tried from another machine then) and lists its events,
# removes the camera and stops the hub. -Short: pair, the camera, the sub
# snapshot and 15 s of sub live view only. Every call here goes to
# 127.0.0.1. The hub is stopped with Stop-Process (TerminateProcess):
# Ctrl+Break is tests/shutdown.rs's. The snapshots and the clip show the camera's
# picture: the caller copies them to a private/ folder and deletes .\qa.
param(
    [Parameter(Mandatory = $true)][string]$Camera,
    [int]$Seconds = 10,
    [int]$Watch = 60,
    [string]$Bin = '',
    [switch]$Short,
    [switch]$NoCamera
)
$CamUser = ''
$CamPass = ''
if ([Console]::IsInputRedirected) {
    $CamUser = [Console]::In.ReadLine()
    $CamPass = [Console]::In.ReadLine()
}
if ($NoCamera) { $CamUser = "none" }
if (-not $CamUser) { Write-Output 'FAILED: no camera login on stdin'; exit 1 }
$Dir = Split-Path -Parent $MyInvocation.MyCommand.Path
if (-not $Bin) { $Bin = Join-Path $Dir 'target\release\camstead-hub.exe' }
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
$log = Join-Path $Out 'hub.log'
# The log colours field names: strip the escapes first.
function Plain { (Get-Content -Path $log) -replace "$([char]27)\[[0-9;]*m", '' }
function Snapshot([string]$stream) {
    $file = Join-Path $Out "snapshot-$stream.jpg"
    $http = & curl.exe -ksS -o $file -w '%{http_code} %{content_type} %{size_download} %{time_total}s' "$Api/v1/cameras/$script:cam/snapshot?stream=$stream" -H "Authorization: Bearer $script:owner"
    Say "snapshot ($stream): $http"
}
function Live([string]$stream, [int]$secs) {
    if (-not (Test-Path $Chrome)) { Say "live ($stream): no Google Chrome, skipped"; return }
    $chromeProfile = Join-Path $Qa "chrome-$stream"
    $viewer = Start-Process -FilePath $Chrome -PassThru -ArgumentList @('--headless=new', "--user-data-dir=$chromeProfile", '--no-first-run',
        '--autoplay-policy=no-user-gesture-required', "http://$Dev/?soak=$stream&seconds=$secs&camera=$script:cam")
    $done = "`"soak`":`"$stream`",`"camera`":`"$script:cam`",`"done`":true"
    for ($i = 0; $i -lt ($secs + 45); $i++) {
        if (Select-String -Path $log -SimpleMatch $done -Quiet) { break }
        Start-Sleep -Seconds 1
    }
    & taskkill.exe /F /T /PID $viewer.Id 2>&1 | Out-Null
    $reports = Plain | Select-String -Pattern ('report=(\{"soak":"' + $stream + '","camera":"[^"]*","second":[^}]*\})')
    $last = $reports | Select-Object -Last 1
    if ($last) {
        Say "live ($stream, headless Chrome, WebRTC): $($last.Matches[0].Groups[1].Value -replace '"camera":"[^"]*",', '')"
        $first = $reports | Where-Object { $_.Matches[0].Groups[1].Value -match '"frames":[1-9]' } | Select-Object -First 1
        if ($first) { Say "live ($stream) first frames by: $($first.Matches[0].Groups[1].Value -replace '"camera":"[^"]*",', '')" }
    } else { Say "live ($stream): no report" }
}

$os = Get-CimInstance Win32_OperatingSystem
Say "machine: $($os.Caption) $($os.Version) $env:PROCESSOR_ARCHITECTURE"
Say "hub: $(& $Bin --version)"
Say "default data dir: $((& $Bin --help | Select-String -Pattern 'default: ([^\]]*AppData[^\]]*)').Matches[0].Groups[1].Value)"

$err = Join-Path $Out 'hub.err.log'
$script:hub = Start-Process -FilePath $Bin -ArgumentList @('--data-dir', $Data, '--no-cloud', '--dev-http', $Dev, 'run') `
    -RedirectStandardOutput $log -RedirectStandardError $err -NoNewWindow -PassThru
$up = $false
$t0 = Get-Date
for ($i = 0; $i -lt 60; $i++) {
    & curl.exe -ksS -o NUL "$Api/v1/hub" 2> $null
    if ($LASTEXITCODE -eq 0) { $up = $true; break }
    Start-Sleep -Milliseconds 500
}
if (-not $up) { Fail 'the API never answered' }
$info = & curl.exe -ksS "$Api/v1/hub" | ConvertFrom-Json
Say ("api: up after {0:n1} s, name {1}, lan {2}" -f ((Get-Date) - $t0).TotalSeconds, $info.name, ($info.lanAddresses -join ', '))

$link = (& $Bin --data-dir $Data pair 2> $null | Select-String -Pattern 'camstead://pair\?\S*').Matches[0].Value
if (-not $link) { Fail 'no pairing link' }
$code = [regex]::Match($link, '[?&]c=([^&]*)').Groups[1].Value
$pair = Hub POST '/v1/pair' (@{ code = $code; deviceName = 'Port check (Windows)'; platform = 'desktop' } | ConvertTo-Json -Compress)
$script:owner = $pair.token
if (-not $script:owner) { Fail "pairing failed: $pair" }
Say "paired: role $((Hub GET '/v1/devices').devices[0].role)"

if ($NoCamera) {
    # No camera (it was off the network): the hub alone, for the LAN check and the stop.
    Say "watch: $Watch s, no camera (LAN check from outside now)"
    Start-Sleep -Seconds $Watch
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
}

$add = @{ brand = 'reolink'; host = $Camera; username = $CamUser; password = $CamPass; name = 'Port check' } | ConvertTo-Json -Compress
$CamPass = ''
$t0 = Get-Date
$r = Hub POST '/v1/cameras' $add
$add = ''
$script:cam = $r.id
if (-not $script:cam) { Fail "no camera (one login tried, stopping): $(($r | ConvertTo-Json -Compress -Depth 4) -replace '\d+\.\d+\.\d+\.\d+', '<ip>')" }
$status = ''
for ($i = 0; $i -lt 120; $i++) {
    $status = (Hub GET "/v1/cameras/$script:cam").status
    if ($status -eq 'online') { break }
    # A refused login: stop before the hub tries again (the camera locks logins after 10).
    if ($status -match 'auth') { Fail "the camera refused the login ($status): stopped" }
    Start-Sleep -Milliseconds 500
}
Say ("camera: {0}, status {1} after {2:n1} s" -f (Hub GET "/v1/cameras/$script:cam").model, $status, ((Get-Date) - $t0).TotalSeconds)
if ($status -ne 'online') { Fail 'the camera never came online' }
$since = (Get-Date).ToUniversalTime()

Start-Sleep -Seconds 2
Snapshot 'sub'
Live 'sub' 15
if ($Short) {
    Hub DELETE "/v1/cameras/$script:cam" | Out-Null
    $script:cam = ''
    Stop-Process -Id $script:hub.Id -Force
    $script:hub.WaitForExit(10000) | Out-Null
    Say "stopped: exited $($script:hub.HasExited)"
    exit 0
}
Snapshot 'main'
Start-Sleep -Seconds 2
Live 'main' 10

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

Say "watch: $Watch s with the camera connected (LAN check from outside now)"
Out-File -FilePath (Join-Path $Out 'watching') -InputObject 'watching'
Start-Sleep -Seconds $Watch
Say "camera after the watch: status $((Hub GET "/v1/cameras/$script:cam").status)"
$ev = Hub GET "/v1/events?cameraId=$script:cam&limit=200"
$list = @($ev.events)
Say "events while connected: $($list.Count) since $($since.ToString('HH:mm:ss'))Z"
foreach ($e in $list) { Say "  event: $(($e | Select-Object kind, startedAt, endedAt, hasSnapshot, hasClip | ConvertTo-Json -Compress))" }
$alarm = @(Plain | Select-String -Pattern 'event|alarm|motion' | Select-String -NotMatch 'soak')
Say "log lines naming event/alarm/motion: $($alarm.Count)"
$alarm | Select-Object -Last 8 | ForEach-Object { Say "  log: $(($_.Line -replace '\d+\.\d+\.\d+\.\d+', '<ip>'))" }

Hub DELETE "/v1/cameras/$script:cam" | Out-Null
$script:cam = ''
Stop-Process -Id $script:hub.Id -Force
$script:hub.WaitForExit(10000) | Out-Null
Say "stopped: exited $($script:hub.HasExited)"
$left = @(Get-Process -Name camstead-hub -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq (Resolve-Path $Bin).Path })
Say "hub processes left from this exe: $($left.Count)"
foreach ($f in @('hub.db', 'identity.pk8', 'tls\key.pem')) {
    $acl = Get-Acl (Join-Path $Data $f)
    $who = ($acl.Access | ForEach-Object { "$($_.IdentityReference):$($_.FileSystemRights)" }) -join ', '
    Say "owner-only $($f -replace '\\', '/'): protected $($acl.AreAccessRulesProtected), $who"
}
$rules = & netsh.exe advfirewall firewall show rule name=all verbose | Select-String -SimpleMatch 'camstead-hub'
Say "firewall rules naming camstead-hub: $(@($rules).Count)"
exit 0
