#!/usr/bin/env bash
# Camera time from the hub and Reolink's cloud connection, on a real
# camera, through the features themselves (README here; ADR 0043):
#   1. the camera's time, network and P2P read raw (before);
#   2. a fresh hub whose zone is HUB_ZONE takes the camera and sets
#      its zone, summer time and clock by itself; read back through the API;
#   3. the owner turns the Reolink cloud connection (P2P) off through the API;
#   4. a second fresh hub checks the camera is still fully on the home
#      network: HTTPS (its time, no write needed), Baichuan (Wi-Fi signal,
#      a picture, pushes), RTSP (a recording through the hub, frames read
#      straight from the camera);
#   5. everything read raw again (after).
# It leaves the camera on HUB_ZONE with P2P off.
# Never a siren, a reboot, a reset, firmware, the admin's password, the
# address or ports. One client at a time: hold the camera lock.
#
#   HUB_ZONE=Europe/London CAM_USER=… CAM_PASS=… nix develop .#rust -c app/tool/lock.sh camera docs/qa/2026-10-17-time-p2p/real_camera_qa.sh <out> <camera>
#
# HUB_ZONE is the zone to leave the camera on, by its IANA name.
# CAM_USER defaults to admin; admin with an empty CAM_PASS is a reset
# camera's factory login. Raw replies (with
# the camera's identifiers) go to the gitignored private/ folder here.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
OUT=${1:?an output folder}
HOST=${2:?pass the camera address}
: "${HUB_ZONE:?set HUB_ZONE to the zone to leave the camera on, such as Europe/London}"
: "${CAM_PASS?set CAM_PASS (empty for a reset camera)}"
CAM_USER=${CAM_USER:-admin}
PORT=${PORT:-18471}
UDP=${UDP:-18571}
DEV=${DEV:-8191}
STAMP=$(date -u +%Y%m%dT%H%M%SZ)
PRIV="$ROOT/docs/qa/2026-10-17-time-p2p/private/run-$STAMP"
mkdir -p "$OUT" "$PRIV"
: > "$OUT/qa.txt"
API=https://127.0.0.1:$PORT
pids=()
say() { printf '%s\n' "$*" | tee -a "$OUT/qa.txt"; }
fail() { say "FAILED: $*"; exit 1; }
stop_hubs() {
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null || true; done
  for p in "${pids[@]}"; do wait "$p" 2>/dev/null || true; done
  pids=()
}
trap stop_hubs EXIT
hub() { # method path [json]: as the hub's owner
  curl -ksS -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" -H 'content-type: application/json' ${3:+-d "$3"}
}

(cd "$ROOT/hub" && cargo build -q -p camstead-hub &&
  cargo build -q -p camstead-reolink --example admin_network_probe --example bc_probe &&
  cargo build -q -p camstead-media --example dump_h264) || exit 1
BIN="$ROOT/hub/target/debug"

# The camera as read raw (one request at a time): time, NTP, P2P (without
# its UID), the weekly maintenance restart. <name>
read_raw() {
  mkdir -p "$PRIV/$1"
  "$BIN/examples/admin_network_probe" "$HOST" "$PRIV/$1" read > "$PRIV/$1/probe.txt" 2>&1 || fail "the $1 read"
  local raw="$PRIV/$1/raw.json"
  jq '{ time: .GetTime.value, ntp: .GetNtp.value.Ntp.enable, p2p: .GetP2p.value.P2p.enable,
        maintenance: .GetAutoMaint.value.AutoMaint }' "$raw" > "$OUT/$1.json"
  local clock
  clock=$(grep -o 'clock [^·]*off by [-0-9]* s)' "$PRIV/$1/probe.txt" || true)
  say "$1: $(jq -c '{timeZone: .time.Time.timeZone, isDst: .time.Time.isDst, dst: (.time.Dst | {enable, offset, start: "\(.startMon)/\(.startWeek)/\(.startWeekday) \(.startHour):\(.startMin)", end: "\(.endMon)/\(.endWeek)/\(.endWeekday) \(.endHour):\(.endMin)"}), ntp, p2p, maintenance}' "$OUT/$1.json")"
  say "$1: $clock (read at $(date -u +%H:%M:%SZ))"
}

start_hub() { # name: a fresh hub, home only, its owner paired
  local data="$PRIV/$1"
  RUST_LOG=info,str0m=warn "$BIN/camstead-hub" --data-dir "$data" --no-cloud --port "$PORT" --udp-port "$UDP" \
    --dev-http "127.0.0.1:$DEV" run > "$PRIV/$1.log" 2>&1 &
  pids+=($!)
  for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
  local link code
  link=$("$BIN/camstead-hub" --data-dir "$data" --port "$PORT" pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
  code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
  owner=$(hub POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | jq -r .token)
  [ -n "$owner" ] && [ "$owner" != null ] || fail "the owner couldn't pair with $1"
}

add_camera() {
  local body
  body=$(jq -cn --arg h "$HOST" --arg p "$CAM_PASS" --arg u "$CAM_USER" '{host:$h, username:$u, password:$p, name:"QA camera"}')
  cam=$(hub POST /v1/cameras "$body" | jq -r .id)
  [ -n "$cam" ] && [ "$cam" != null ] || fail "the camera wasn't added"
  for _ in $(seq 1 120); do [ "$(hub GET "/v1/cameras/$cam" | jq -r .status)" = online ] && return; sleep 0.5; done
  fail "the camera isn't online"
}

wait_time_state() { # the camera's line in GET /v1/hub/time once it's been checked
  local s
  for _ in $(seq 1 120); do
    s=$(hub GET /v1/hub/time | jq -c --arg c "$cam" '.cameras[] | select(.cameraId == $c)')
    case $(printf '%s' "$s" | jq -r .state) in inStep|nearest|noZone|failed) printf '%s' "$s"; return ;; esac
    sleep 2
  done
  fail "the hub never checked the camera's time"
}

say "# Camera time from the hub and the Reolink cloud connection ($STAMP, camera $HOST)"
read_raw before

say ""
say "## 1. A fresh hub with its own zone sets the camera's zone by itself"
start_hub hub-a
say "PUT /v1/hub/time: $(hub PUT /v1/hub/time '{"timeZone":"'"$HUB_ZONE"'"}' | jq -c '{timeZone, syncCameras}')"
t0=$(date +%s)
add_camera
say "camera added and online after $(( $(date +%s) - t0 )) s"
line=$(wait_time_state)
say "GET /v1/hub/time (this camera) after $(( $(date +%s) - t0 )) s: $(printf '%s' "$line" | jq -c 'del(.cameraId)')"
say "GET …/time: $(hub GET "/v1/cameras/$cam/time" | jq -c '{utcOffsetMinutes, dst: (.dst | {enabled, offsetMinutes, start, end}), dstNow, localTime, driftSeconds, ntp, follows}') at $(date -u +%H:%M:%SZ)"
say "activity: $(hub GET /v1/audit | jq -c '[.entries[] | select(.action == "cameraSettings" or .action == "hubTimeChanged") | {actor, action, detail}]')"
sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub-a.log" | grep "camstead_hub::camera_time" > "$OUT/hub-a-time.log" || true

say ""
say "## 2. The owner turns Reolink's cloud connection off"
net=$(hub GET "/v1/cameras/$cam/network")
say "before: p2p $(printf '%s' "$net" | jq -c .p2p)"
body=$(printf '%s' "$net" | jq -c '{revision, p2p: false}')
after=$(hub PUT "/v1/cameras/$cam/network" "$body")
say "PUT {p2p:false}: p2p $(printf '%s' "$after" | jq -c .p2p), moving $(printf '%s' "$after" | jq -c .moving), error $(printf '%s' "$after" | jq -c .error)"
[ "$(printf '%s' "$after" | jq -r .p2p)" = false ] || fail "P2P is still on"
say "GET again: p2p $(hub GET "/v1/cameras/$cam/network" | jq -c .p2p); status $(hub GET "/v1/cameras/$cam" | jq -r .status)"
stop_hubs
sleep 3

say ""
say "## 3. Still on the home network: a second fresh hub"
start_hub hub-b
hub PUT /v1/hub/time '{"timeZone":"'"$HUB_ZONE"'"}' > /dev/null
t0=$(date +%s)
add_camera
say "HTTPS + Baichuan login, RTSP: added and online after $(( $(date +%s) - t0 )) s"
say "Baichuan Wi-Fi signal: $(curl -sS "http://127.0.0.1:$DEV/dev/cameras/$cam/wifi")"
code=$(curl -ksS -o "$PRIV/snapshot.jpg" -w '%{http_code} %{size_download}' "$API/v1/cameras/$cam/snapshot" -H "Authorization: Bearer $owner")
say "picture (Baichuan): HTTP $code bytes; starts $(od -An -tx1 -N3 "$PRIV/snapshot.jpg" | tr -d ' ') (ffd8ff: a JPEG)"
rec=$(hub POST "/v1/cameras/$cam/recording" '{"stream":"sub"}' | jq -r .clip.id)
sleep 10
done_clip=$(hub DELETE "/v1/cameras/$cam/recording/$rec")
say "a 10 s recording through the hub (RTSP sub; capture starts at the next keyframe): $(printf '%s' "$done_clip" | jq -c '.clip | {durationMs, sizeBytes, recording}')"
curl -ksS "$API/v1/clips/$rec" -H "Authorization: Bearer $owner" -o "$PRIV/recording.mp4"
say "ffprobe: $(ffprobe -v error -count_frames -select_streams v:0 -show_entries stream=codec_name,width,height,nb_read_frames -of csv=p=0 "$PRIV/recording.mp4")"
line=$(wait_time_state)
say "time check: $(printf '%s' "$line" | jq -c '{state, changedAt}') (no changedAt: nothing to write)"
say "GET …/time: $(hub GET "/v1/cameras/$cam/time" | jq -c '{utcOffsetMinutes, dstNow, localTime, driftSeconds, follows}') at $(date -u +%H:%M:%SZ)"
say "writes by Hub time on this hub: $(hub GET /v1/audit | jq '[.entries[] | select(.actor == "Hub time")] | length')"
say "network: $(hub GET "/v1/cameras/$cam/network" | jq -c '{p2p, upnp, services: [.services[] | select(.enabled) | .kind]}')"
stop_hubs
sleep 3

say ""
say "## 4. The camera on its own, one client at a time"
"$BIN/examples/bc_probe" "$HOST" 15 > "$PRIV/bc_probe.txt" 2>&1 || true
say "Baichuan: $(grep -c '^logged in' "$PRIV/bc_probe.txt") login, $(grep -c '^subscribed' "$PRIV/bc_probe.txt") subscription, $(grep -cE 'alarm|privacy|push cmd' "$PRIV/bc_probe.txt") pushes in 15 s ($(grep -oE 'privacy|alarm' "$PRIV/bc_probe.txt" | sort | uniq -c | tr -s ' ' | tr '\n' ' '))"
"$BIN/examples/dump_h264" "rtsp://$HOST/h264Preview_01_sub" "$PRIV/sub.h264" 5 > "$PRIV/dump.txt" 2>&1 || true
say "RTSP straight from the camera, 5 s of sub: $(ffprobe -v error -count_frames -select_streams v:0 -show_entries stream=width,height,nb_read_frames -of csv=p=0 "$PRIV/sub.h264" 2>/dev/null || echo 'no frames')"
read_raw after

say ""
say "## Before and after"
for k in timeZone isDst; do
  say "$k: $(jq -c ".time.Time.$k" "$OUT/before.json") → $(jq -c ".time.Time.$k" "$OUT/after.json")"
done
say "Dst: $(jq -c '.time.Dst' "$OUT/before.json") → $(jq -c '.time.Dst' "$OUT/after.json")"
say "p2p: $(jq -c .p2p "$OUT/before.json") → $(jq -c .p2p "$OUT/after.json"); ntp: $(jq -c .ntp "$OUT/before.json") → $(jq -c .ntp "$OUT/after.json")"
say "maintenance restart (camera's local time): $(jq -c .maintenance "$OUT/after.json")"
