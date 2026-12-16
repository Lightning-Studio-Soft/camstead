#!/usr/bin/env bash
# The Hikvision driver through a fresh hub (ADR 0053), against the driver
# tests' fake ISAPI device (`examples/fake_isapi.rs`) in front of a test
# pattern. Nothing from a real home, no real camera, no emulator. From the
# repo root, in `nix develop .#rust`:
#   docs/qa/2026-10-18-hikvision/hikvision_qa.sh <out dir>
# The camera: mediamtx + ffmpeg at /Streaming/Channels/101 (H.265,
# 1280x720) and /102 (H.264, 640x360), and the fake device over HTTPS
# (self-signed, Digest) saying so, with PTZ, two-way audio, a white light,
# privacy masks and an alert stream.
# The hub: a wrong password with no brand (the probe picks Hikvision; one
# try only), the camera added as `hikvision`, live frames at headless
# Chrome, a person walking past as hub events, the alert stream dropped and
# back, snapshots, a PTZ preset round trip, the codec switch (the test
# pattern's main then restarts in H.264, as the camera's encoder would), the
# light and privacy mode, a restart from what was saved (the pinned
# certificate), removal. PORT/UDP/DEV_PORT/RTSP/ISAPI move it when another
# QA runs.
set -uo pipefail
OUT=${1:?out dir}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-18-hikvision/private/run
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=${PORT:-18960} UDP=${UDP:-18961} DEV=${DEV_PORT:-18962} RTSP=${RTSP:-18966} ISAPI=${ISAPI:-18970}
ISAPI_TLS=$((ISAPI + 1))
API=https://127.0.0.1:$PORT
HUB=$ROOT/hub/target/debug/camstead-hub
FAKE=$ROOT/hub/target/debug/examples/fake_isapi
PASSWORD=Camstead-QA-2026
NAME="QA Hikvision"
pids=()
hub_pid=
cleanup() {
  [ -n "$hub_pid" ] && kill "$hub_pid" 2>/dev/null
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
}
trap cleanup EXIT
: > "$OUT/qa.txt"
fails=0
say() { printf '%s\n' "$*" | tee -a "$OUT/qa.txt"; }
check() { # name condition…
  local name=$1
  shift
  if "$@"; then say "PASS  $name"; else say "FAIL  $name"; fails=$((fails + 1)); fi
}
call() { # method path [x: a JSON body on stdin] [curl options]: as the owner
  local method=$1 path=$2 body=()
  shift 2
  if [ "${1:-}" = x ]; then body=(--data-binary @-); shift; fi
  curl -ksS -X "$method" "$API$path" -H "Authorization: Bearer ${owner:-}" -H 'content-type: application/json' \
    "${body[@]}" "$@"
}
device() { curl -ksS -X "$1" "http://127.0.0.1:$ISAPI$2"; }
plain() { sed 's/\x1b\[[0-9;]*m//g' "${1:-$PRIV/hub.log}"; }
log_has() { plain | grep -q "$1"; }
wait_for() { # seconds command…: until it succeeds
  local until=$((SECONDS + $1))
  shift
  while ((SECONDS < until)); do "$@" && return 0; sleep 0.5; done
  return 1
}
start_hub() {
  RUST_LOG=info,str0m=warn,camstead_hikvision=debug "$HUB" --data-dir "$PRIV/hub" --port "$PORT" --udp-port "$UDP" \
    --no-cloud --dev-http "127.0.0.1:$DEV" run >> "$PRIV/hub.log" 2>&1 &
  hub_pid=$!
  for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && return 0; sleep 0.5; done
  say "FAIL  the hub didn't start"
  exit 1
}
publish() { # path codec size: the pid in $last
  local enc=(-c:v libx264 -preset ultrafast -tune zerolatency)
  [ "$2" = h265 ] && enc=(-c:v libx265 -preset ultrafast -tune zerolatency -x265-params log-level=error)
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=$3:rate=10" "${enc[@]}" -g 10 -pix_fmt yuv420p \
    -f rtsp "rtsp://127.0.0.1:$RTSP/Streaming/Channels/$1" >> "$PRIV/ffmpeg-$1.log" 2>&1 &
  last=$!
  pids+=("$last")
}

say "Hikvision QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git rev-parse --short HEAD) (and the working tree)"
(cd "$ROOT/hub" && cargo build -q -p camstead-hub && cargo build -q -p camstead-hikvision --example fake_isapi) || exit 1

# 1. The camera: a test pattern behind the fake device. mediamtx writes a
# key where it runs: private/.
printf 'logLevel: warn\nrtspAddress: 127.0.0.1:%s\nrtpAddress: :18978\nrtcpAddress: :18979\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\npaths:\n  all_others:\n' "$RTSP" > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
publish 101 h265 1280x720
main_pid=$last
publish 102 h264 640x360
ffmpeg -nostdin -loglevel error -f lavfi -i testsrc2=size=640x360 -frames:v 1 "$PRIV/snapshot.jpg"
"$FAKE" --http-port "$ISAPI" --https-port "$ISAPI_TLS" --rtsp-port "$RTSP" --snapshot "$PRIV/snapshot.jpg" \
  --heartbeat-secs 5 > "$PRIV/fake.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 40); do grep -q 'fake ISAPI device' "$PRIV/fake.log" && break; sleep 0.25; done
CAM=127.0.0.1:$ISAPI_TLS
say "1. $(head -1 "$PRIV/fake.log" | sed 's/sha256 \([0-9a-f]\{12\}\).*/sha256 \1…/'); RTSP 127.0.0.1:$RTSP (101 H.265, 102 H.264)"

start_hub
link=$("$HUB" --data-dir "$PRIV/hub" --port "$PORT" --no-cloud pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(printf '{"code":"%s","deviceName":"Owner (QA)","platform":"desktop"}' "$code" | call POST /v1/pair x | jq -r .token)
check "2. a fresh hub (no cloud), paired as its owner" test -n "$owner" -a "$owner" != null

# 3. No brand and a wrong password: the probe finds Hikvision, which tries
# the login once.
wrong=$(printf '{"host":"%s","username":"admin","password":"not-the-password"}' "$CAM" | call POST /v1/cameras x)
say "3. no brand, wrong password: $(printf '%s' "$wrong" | jq -c .error)"
check "   refused as a wrong password" test "$(printf '%s' "$wrong" | jq -r .error.code)" = camera_auth_failed
state=$(device GET /qa/state)
check "   the device saw one wrong login, the Hikvision driver said so" \
  test "$(printf '%s' "$state" | jq .wrongLogins)" = 1 -a -n "$(plain | grep 'refused the login; not trying it again')"

# 4. Added as `hikvision`.
camera=$(printf '{"brand":"hikvision","host":"%s","username":"admin","password":"%s","name":"%s"}' "$CAM" "$PASSWORD" "$NAME" | call POST /v1/cameras x)
id=$(printf '%s' "$camera" | jq -r .id)
say "4. added: $(printf '%s' "$camera" | jq -c '{brand, model, firmware, status, streams: [.streams[] | "\(.id) \(.codec) \(.width)x\(.height)"]}')"
say "   capabilities $(printf '%s' "$camera" | jq -c .capabilities)"
check "   brand hikvision, its model, PTZ presets, talk, light, privacy, the codec switch, people" \
  test "$(printf '%s' "$camera" | jq -r '[.brand, .model, .capabilities.ptz.presets, .capabilities.talk, .capabilities.light, .capabilities.privacy, .capabilities.codecSwitch, (.capabilities.detections | index("person") != null)] | map(tostring) | join(" ")')" \
  = "hikvision Hikvision DS-2CD2387G2-LU true true true true true true"
online() { [ "$(call GET "/v1/cameras/$id" | jq -r .status)" = online ]; }
check "   online" wait_for 40 online
check "   the hub pulls the sub stream (main waits for a viewer)" wait_for 30 log_has "streaming source=$NAME/sub"
say "   $(plain | grep -o "streaming source=$NAME/[a-z]*" | sort -u | tr '\n' ' ')"
say "   linkages: $(plain | grep -o 'the camera now sends these events.*' | head -1)"

# 5. Live frames at a headless WebRTC client (the hub console's soak).
# Chrome's singleton socket must fit a Unix socket path: a short TMPDIR.
CHROME_TMP=$(mktemp -d /dev/shm/cs-hik.XXXXXX)
TMPDIR=$CHROME_TMP google-chrome-stable --headless=new --disable-gpu --no-first-run --user-data-dir="$CHROME_TMP/profile" \
  --autoplay-policy=no-user-gesture-required "http://127.0.0.1:$DEV/?soak=sub&seconds=12" > "$PRIV/chrome.log" 2>&1 &
chrome=$!
pids+=("$chrome")
sleep 16
kill "$chrome" 2>/dev/null
wait "$chrome" 2>/dev/null
rm -rf "$CHROME_TMP"
plain | sed -n 's/.*dev report report=//p' | grep '"soak"' | grep -v '"done"' > "$PRIV/soak.jsonl"
frames=$(jq -s 'map(.frames // 0) | max' "$PRIV/soak.jsonl")
size=$(jq -rs 'last.size' "$PRIV/soak.jsonl")
say "5. headless Chrome, sub stream: $frames frames decoded in $(wc -l < "$PRIV/soak.jsonl") s, picture $size"
check "   live frames arrived" test "${frames:-0}" -gt 20

# 6. A person walks past: the device's alert stream, the hub's events.
persons() { call GET "/v1/events?cameraId=$id" | jq '[.events[] | select(.kind == "person")] | length'; }
person_events() { [ "$(persons)" -ge "$1" ]; }
all_ended() { [ "$(call GET "/v1/events?cameraId=$id" | jq '[.events[] | select(.endedAt == null)] | length')" = 0 ]; }
streams_seen() { [ "$(device GET /qa/state | jq .alertStreams)" -ge "$1" ]; }
device POST "/qa/person?seconds=4" > /dev/null
check "6. a person walking past is a person event" wait_for 20 person_events 1
check "   that ends when they've gone" wait_for 20 all_ended
say "   events: $(call GET "/v1/events?cameraId=$id" | jq -c '[.events[] | {kind, startedAt, endedAt}]')"

# 7. The device drops its alert stream; the driver reconnects by itself.
device POST /qa/drop > /dev/null
check "7. the alert stream came back" wait_for 15 streams_seen 2
before=$(persons)
device POST "/qa/person?seconds=3" > /dev/null
check "   and the next person is an event too" wait_for 20 person_events $((before + 1))
check "   the camera stayed online" online
wait_for 20 all_ended

# 8. Snapshots.
http=$(call GET "/v1/cameras/$id/snapshot?stream=main" -o "$PRIV/snap.jpg" -w '%{http_code}')
say "8. snapshot: HTTP $http, $(file -b "$PRIV/snap.jpg" | cut -d, -f1-3)"
check "   a JPEG" sh -c "file -b '$PRIV/snap.jpg' | grep -q JPEG"

# 9. PTZ: presets saved, moved between, renamed, deleted.
gate=$(printf '{"name":"QA gate"}' | call POST "/v1/cameras/$id/ptz/presets" x)
gate_id=$(printf '%s' "$gate" | jq .id)
gate_at=$(device GET /qa/state | jq -c '[.pan, .tilt]')
printf '{"action":"move","direction":"left","speed":40}' | call POST "/v1/cameras/$id/ptz" x > /dev/null
sleep 0.5
printf '{"action":"stop"}' | call POST "/v1/cameras/$id/ptz" x > /dev/null
porch=$(printf '{"name":"QA porch"}' | call POST "/v1/cameras/$id/ptz/presets" x)
porch_id=$(printf '%s' "$porch" | jq .id)
porch_at=$(device GET /qa/state | jq -c '[.pan, .tilt]')
say "9. saved $gate at $gate_at, then $porch at $porch_at"
went=$(printf '{"action":"preset","preset":%s}' "$gate_id" | call POST "/v1/cameras/$id/ptz" x -o /dev/null -w '%{http_code}')
at=$(device GET /qa/state | jq -c '[.pan, .tilt]')
check "   gone to the gate (HTTP $went): $at" test "$went $at" = "204 $gate_at"
renamed=$(printf '{"name":"QA back porch"}' | call PATCH "/v1/cameras/$id/ptz/presets/$porch_id" x)
kept=$(device GET /qa/state | jq -c --argjson p "$porch_id" '.presets[] | select(.id == $p) | [.pan, .tilt]')
check "   renamed $(printf '%s' "$renamed" | jq -c .), its position kept" test "$kept" = "$porch_at"
gone=$(call DELETE "/v1/cameras/$id/ptz/presets/$gate_id" -o /dev/null -w '%{http_code}')
left=$(call GET "/v1/cameras/$id/ptz/presets" | jq -c '[.presets[].name]')
check "   deleted the gate (HTTP $gone): $left" test "$gone $left" = '204 ["QA back porch"]'

# 10. The codec switch (owner only), then the camera's encoder restarts in H.264.
codec=$(call GET "/v1/cameras/$id/codec")
say "10. GET codec: $(printf '%s' "$codec" | jq -c .)"
switched=$(printf '{"codec":"h264"}' | call PUT "/v1/cameras/$id/codec" x)
say "    PUT codec h264: $(printf '%s' "$switched" | jq -c .)"
check "    switched and read back" test "$(printf '%s' "$switched" | jq -r '[.canSwitch, .encoders[0].codec] | map(tostring) | join(" ")')" = "false h264"
kill "$main_pid"
sleep 1
publish 101 h264 1280x720
main_h264() { [ "$(call GET "/v1/cameras/$id" | jq -r '.streams[] | select(.id == "main") | .codec')" = h264 ]; }
check "    the hub follows the main stream to H.264" wait_for 40 main_h264
say "    streams now: $(call GET "/v1/cameras/$id" | jq -c '[.streams[] | "\(.id) \(.codec)"]')"
check "    no switch left to offer" test "$(call GET "/v1/cameras/$id" | jq .capabilities.codecSwitch)" != true

# 11. The white light and privacy mode.
on=$(printf '{"on":true,"brightness":70}' | call PUT "/v1/cameras/$id/light" x)
off=$(printf '{"on":false}' | call PUT "/v1/cameras/$id/light" x)
check "11. light on $(printf '%s' "$on" | jq -c .), off $(printf '%s' "$off" | jq -c .)" \
  test "$(printf '%s %s' "$(printf '%s' "$on" | jq .on)" "$(printf '%s' "$off" | jq .on)")" = "true false"
private=$(printf '{"on":true}' | call PUT "/v1/cameras/$id/privacy" x | jq -r .status)
public=$(printf '{"on":false}' | call PUT "/v1/cameras/$id/privacy" x | jq -r .status)
check "    privacy mode: $private, then $public" test "$private" = privacy -a "$public" != privacy

# 12. A restart: the camera comes back from what was saved (pin included).
opened=$(device GET /qa/state | jq .alertStreams)
kill "$hub_pid"
wait "$hub_pid" 2>/dev/null
hub_pid=
mv "$PRIV/hub.log" "$PRIV/hub.log.1"
start_hub
check "12. online again after a restart" wait_for 60 online
check "    streaming again" wait_for 30 log_has "streaming source=$NAME/sub"
check "    its alert stream opened again" wait_for 30 streams_seen $((opened + 1))
before=$(persons)
device POST "/qa/person?seconds=3" > /dev/null
check "    events again" wait_for 20 person_events $((before + 1))

# 13. What the logs and the device say.
check "13. no camera password in the hub's logs" sh -c "! grep -qF '$PASSWORD' '$PRIV/hub.log' '$PRIV/hub.log.1'"
state=$(device GET /qa/state)
say "    device: $(printf '%s' "$state" | jq -c '{wrongLogins, loggedIn, alertStreams}')"
check "    still the one wrong login from step 3" test "$(printf '%s' "$state" | jq .wrongLogins)" = 1
code=$(call DELETE "/v1/cameras/$id" -o /dev/null -w '%{http_code}')
check "14. removed (HTTP $code)" test "$code" = 204

plain "$PRIV/hub.log.1" | grep -E 'camstead_hikvision|alert stream|stream codec|event started' | head -60 > "$OUT/hub_hikvision.log"
say "-- $fails failed"
exit $((fails > 0))
