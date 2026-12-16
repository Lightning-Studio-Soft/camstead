#!/usr/bin/env bash
# The Dahua driver end to end on this machine (ADR 0054, README here), from
# the repo root in `nix develop .#rust`:
#   docs/qa/2026-10-18-dahua/dahua_qa.sh <out dir>
#
# No camera: the fake Dahua device from camstead-dahua's tests (its HTTP
# API behind Digest, examples/fake_dahua.rs) says it has an H.265 main and
# an H.264 sub, and points them at mediamtx serving a test pattern at
# /cam/realmonitor (mediamtx ignores the query, so channel=1&subtype=0 and
# subtype=1 are the same picture). A fresh hub adds it without a brand (its
# probe picks dahua), after one wrong password; then: live frames in
# headless Chrome through the hub console (WebRTC), a person and a car from
# the fake's event stream as hub events, a PTZ preset saved, renamed, gone
# to and deleted, the owner's codec switch read back, a snapshot, and the
# event stream dropped and attached again. Never the test camera, never
# a siren, never GET /v1/discovery (the Reolink driver would scan the LAN).
# Ports: fake 18680, RTSP 18682 (RTP 18684/18685), hub 18690 (UDP 18691,
# console 18692). Results in <out>/results.txt.
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(git rev-parse --show-toplevel)
QA=$ROOT/docs/qa/2026-10-18-dahua
PRIV=$QA/private/run
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
FAKE_PORT=18680 RTSP=18682 PORT=18690 UDP=18691 DEV=18692
PASS=qa-dahua-pass
FAKE=http://127.0.0.1:$FAKE_PORT
API=https://127.0.0.1:$PORT
export CARGO_INCREMENTAL=0
pids=()
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done; }
trap cleanup EXIT
: > "$OUT/results.txt"
say() { printf '%s\n' "$*" | tee -a "$OUT/results.txt"; }
fails=0
check() { # check <name> <condition…>
  local name=$1; shift
  if "$@"; then say "PASS  $name"; else say "FAIL  $name"; fails=$((fails + 1)); fi
}
log() { sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log"; }
hub() { # method path [json]: as the owner
  curl -ksS -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" -H 'content-type: application/json' ${3:+-d "$3"}
}
code_of() { # method path [json]: the HTTP status only
  curl -ksS -o /dev/null -w '%{http_code}' -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" -H 'content-type: application/json' ${3:+-d "$3"}
}
state() { curl -sS "$FAKE/_fake/state"; }
event() { curl -sS -X POST "$FAKE/_fake/event" --data-binary "$1" > /dev/null; }
wait_for() { # wait_for <seconds> <command…>
  local until=$((SECONDS + $1)); shift
  while ((SECONDS < until)); do "$@" && return 0; sleep 0.5; done
  return 1
}
say "Dahua QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80) (and the working tree)"

# 1. The picture: mediamtx + an ffmpeg test pattern (H.264 640x360, 10 fps,
#    a keyframe a second); a still from the same pattern for the snapshot.
printf 'logLevel: warn\nrtspAddress: :%s\nrtpAddress: :18684\nrtcpAddress: :18685\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\napi: no\nmetrics: no\npprof: no\nplayback: no\npaths:\n  all_others:\n' "$RTSP" > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 4
ffmpeg -nostdin -loglevel error -re -f lavfi -i testsrc2=size=640x360:rate=10 -c:v libx264 -preset ultrafast -tune zerolatency \
  -g 10 -keyint_min 10 -sc_threshold 0 -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$RTSP/cam/realmonitor" > "$PRIV/ffmpeg.log" 2>&1 &
pids+=($!)
ffmpeg -nostdin -loglevel error -f lavfi -i testsrc2=size=640x360 -frames:v 1 -y "$PRIV/snap.jpg"

# 2. The fake Dahua and a fresh hub.
cd "$ROOT/hub" || exit 1
cargo build -q -p camstead-hub || exit 1
cargo build -q -p camstead-dahua --example fake_dahua || exit 1
target/debug/examples/fake_dahua --port "$FAKE_PORT" --rtsp-port "$RTSP" --password "$PASS" --main-codec H.265 \
  --snapshot "$PRIV/snap.jpg" > "$PRIV/fake.log" 2>&1 &
pids+=($!)
RUST_LOG=info,str0m=warn,camstead_dahua=debug target/debug/camstead-hub --data-dir "$PRIV/hub" --no-cloud \
  --port "$PORT" --udp-port "$UDP" --dev-http "127.0.0.1:$DEV" run > "$PRIV/hub.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
link=$(target/debug/camstead-hub --data-dir "$PRIV/hub" --port "$PORT" pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
pcode=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(hub POST /v1/pair "{\"code\":\"$pcode\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | jq -r .token)
check "the owner paired" test -n "$owner" -a "$owner" != null
hub PUT /v1/storage/target '{"target":{"kind":"hub"},"retentionDays":30,"hubDays":2,"whenFull":"delete_oldest","keepFreePercent":1}' > /dev/null

# 3. Added without a brand, after a wrong password (tried once, then held).
for try in 1 2; do
  r=$(hub POST /v1/cameras "{\"host\":\"127.0.0.1:$FAKE_PORT\",\"username\":\"admin\",\"password\":\"not-the-password\",\"name\":\"Porch\"}")
  say "wrong password, try $try: $(echo "$r" | jq -c .error)"
done
failed=$(state | jq .failedLogins)
check "a wrong password reached the camera once, not twice (failed logins: $failed)" test "$failed" = 1
cam_json=$(hub POST /v1/cameras "{\"host\":\"127.0.0.1:$FAKE_PORT\",\"username\":\"admin\",\"password\":\"$PASS\",\"name\":\"Porch\"}")
cam=$(echo "$cam_json" | jq -r .id)
say "added: $(echo "$cam_json" | jq -c '{brand, model, firmware, streams: [.streams[] | {id, codec, width, height}], ptz: .capabilities.ptz, siren: .capabilities.siren, light: .capabilities.light, talk: .capabilities.talk, privacy: .capabilities.privacy, detections: .capabilities.detections}')"
check "the hub's probe picked the dahua driver" test "$(echo "$cam_json" | jq -r .brand)" = dahua
check "it came online" wait_for 30 sh -c "curl -ksS '$API/v1/cameras/$cam' -H 'Authorization: Bearer $owner' | jq -e '.status == \"online\"' > /dev/null"
check "one event stream attached" wait_for 10 sh -c "curl -sS '$FAKE/_fake/state' | jq -e '.liveAttaches == 1' > /dev/null"

# 4. Live frames in headless Chrome (the console's soak viewer, sub).
google-chrome-stable --headless=new --disable-gpu --no-first-run --user-data-dir="$PRIV/chrome" \
  --autoplay-policy=no-user-gesture-required "http://127.0.0.1:$DEV/?soak=sub&seconds=12" > "$PRIV/chrome.log" 2>&1 &
chrome=$!
pids+=($chrome)
for _ in $(seq 1 60); do log | grep -q '"soak":"sub","done":true' && break; sleep 1; done
kill "$chrome" 2>/dev/null
last=$(log | grep -oE 'report=[{]"soak":"sub",("camera":"[^"]*",)?"second":[^}]*[}]' | tail -1)
say "live (headless Chrome, WebRTC): ${last:-no report}"
frames=$(printf '%s' "${last#report=}" | jq -r '.frames // 0' 2>/dev/null || echo 0)
check "live frames reached the WebRTC viewer ($frames)" test "${frames:-0}" -gt 50

# 5. Events from the camera's stream: a person (SmartMotionHuman), a car
#    across a tripwire (CrossLineDetection, Vehicle).
kinds() { hub GET "/v1/events?cameraId=$cam" | jq -r '[.events[].kind] | sort | unique | join(",")'; }
has_kind() { kinds | tr ',' '\n' | grep -qx "$1"; }
event "Code=SmartMotionHuman;action=Start;index=0"
sleep 3
event "Code=SmartMotionHuman;action=Stop;index=0"
check "a person on the camera's event stream became a hub event" wait_for 10 has_kind person
event 'Code=CrossLineDetection;action=Pulse;index=0;data={"Object":{"ObjectType":"Vehicle","BoundingBox":[2992,1136,4960,5192]},"Direction":"LeftToRight"}'
check "a car across a tripwire became a vehicle event" wait_for 10 has_kind vehicle
say "events: $(hub GET "/v1/events?cameraId=$cam" | jq -c '[.events[] | {kind, startedAt, endedAt}] | .[:4]')"

# 6. A PTZ preset round trip through the hub's API.
p=$(hub POST "/v1/cameras/$cam/ptz/presets" '{"name":"Gate"}')
pid=$(echo "$p" | jq -r .id)
say "preset saved: $(echo "$p" | jq -c .)"
r=$(hub PATCH "/v1/cameras/$cam/ptz/presets/$pid" '{"name":"Front gate"}')
say "renamed: $(echo "$r" | jq -c .)"
check "the preset reads back renamed" test "$(hub GET "/v1/cameras/$cam/ptz/presets" | jq -r ".presets[] | select(.id == $pid) | .name")" = "Front gate"
check "going to it answers 204" test "$(code_of POST "/v1/cameras/$cam/ptz" "{\"action\":\"preset\",\"preset\":$pid}")" = 204
check "the camera was sent GotoPreset $pid" sh -c "curl -sS '$FAKE/_fake/state' | jq -e '.ptz | index(\"start GotoPreset 0 $pid\")' > /dev/null"
check "a move and its stop answer 204" test "$(code_of POST "/v1/cameras/$cam/ptz" '{"action":"move","direction":"left","speed":32}')$(code_of POST "/v1/cameras/$cam/ptz" '{"action":"stop"}')" = 204204
check "deleting it answers 204" test "$(code_of DELETE "/v1/cameras/$cam/ptz/presets/$pid")" = 204
check "the camera has no preset left" test "$(state | jq '.presets | length')" = 0
say "PTZ sent: $(state | jq -c .ptz)"

# 7. The owner switches main from H.265 to H.264 (the hub's codec route,
#    ADR 0051); read back, and the camera read again by the hub after it.
check "capabilities say it can switch" test "$(hub GET "/v1/cameras/$cam" | jq -r .capabilities.codecSwitch)" = true
d=$(hub GET "/v1/cameras/$cam/codec")
say "codec: $(echo "$d" | jq -c .)"
r=$(hub PUT "/v1/cameras/$cam/codec" '{"codec":"h264"}')
say "switched: $(echo "$r" | jq -c .)"
check "the encoders read back H.264" test "$(echo "$r" | jq -r '[.encoders[] | select(.codec == "h265")] | length')" = 0
check "the camera's main is H.264 now" test "$(state | jq -r .mainCodec)" = H.264
no_switch() { [ "$(hub GET "/v1/cameras/$cam" | jq -r '.capabilities.codecSwitch // false')" = false ]; }
check "the hub read the camera again: nothing left to switch" wait_for 20 no_switch

# 8. A snapshot.
http=$(curl -ksS -o "$PRIV/snapshot.jpg" -w '%{http_code} %{content_type} %{size_download}' "$API/v1/cameras/$cam/snapshot?stream=sub" -H "Authorization: Bearer $owner")
say "snapshot: $http ($(file -b "$PRIV/snapshot.jpg" | cut -d, -f1))"
check "the snapshot is a JPEG" sh -c "file -b '$PRIV/snapshot.jpg' | grep -q JPEG"

# 9. The camera drops its event stream: the hub attaches again, events go on.
curl -sS -X POST "$FAKE/_fake/drop" > /dev/null
check "the hub attached again" wait_for 20 sh -c "curl -sS '$FAKE/_fake/state' | jq -e '.attaches >= 2 and .liveAttaches == 1' > /dev/null"
before=$(hub GET "/v1/events?cameraId=$cam" | jq '[.events[] | select(.kind == "person")] | length')
event "Code=SmartMotionHuman;action=Start;index=0"
sleep 2
event "Code=SmartMotionHuman;action=Stop;index=0"
more() { (($(hub GET "/v1/events?cameraId=$cam" | jq '[.events[] | select(.kind == "person")] | length') > before)); }
check "a person after the reconnect is an event too" wait_for 10 more

# 10. What the camera and the log saw.
s=$(state)
say "the fake: $(echo "$s" | jq -c '{failedLogins, goodLogins, attaches, liveAttaches, requests, mainCodec, subCodec}')"
check "still one failed login in all" test "$(echo "$s" | jq .failedLogins)" = 1
check "no password in the hub log" sh -c "! grep -q -e '$PASS' -e not-the-password '$PRIV/hub.log'"
log | grep -E "Dahua|dahua|refused the login" | grep -vE "DEBUG" | sed -E 's/^\S+\s+//' | head -12 | tee -a "$OUT/results.txt"
say "-- $fails failed"
exit $((fails > 0))
