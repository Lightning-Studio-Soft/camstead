#!/usr/bin/env bash
# The Xiongmai DVRIP driver end to end on this machine (ADR 0057, README
# here), from the repo root in `nix develop .#rust`:
#   docs/qa/2026-10-19-dvrip/dvrip_qa.sh <out dir>
#
# No camera: the fake DVRIP device from camstead-dvrip's tests
# (examples/fake_dvrip.rs, which includes tests/fake) on 127.0.0.1:34567,
# DVRIP's own port, since a preset reaches the driver with the bare
# address. Its RTSP server takes Xiongmai's path with the login inside
# (/user=…&password=…&channel=N&stream=S.sdp?real_stream), checks it and
# relays to mediamtx (which can't serve such a path): test patterns xm_main
# (H.264), xm_main265 (H.265, what main sends until the codec switch) and
# xm_sub. A fresh hub adds it through the `xiongmai` preset after a wrong
# password (tried once, then held); then: live frames in headless Chrome
# through the hub console (WebRTC) and main through the hub's live_probe,
# a motion and a person from the device's alarms as hub events, a preset
# round trip, the owner's codec switch read back (main then plays H.264),
# a snapshot, the sessions dropped and logged into again, a 4-channel kit
# on 34568 (choose_channel, one channel added and playing), removal
# logging out. Never the test camera, never a siren, never
# GET /v1/discovery (the hub would scan the home network).
# Ports: DVRIP 34567 and 34568, control 18711/18731, RTSP 18712/18732,
# mediamtx 18714 (RTP 18716/18717), hub 18720 (UDP 18721, console 18722).
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(git rev-parse --show-toplevel)
QA=$ROOT/docs/qa/2026-10-19-dvrip
PRIV=$QA/private/run
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
MTX=18714 PORT=18720 UDP=18721 DEV=18722
PASS=qa-xm-pass-2026
CTL=http://127.0.0.1:18711
KIT=http://127.0.0.1:18731
API=https://127.0.0.1:$PORT
export CARGO_INCREMENTAL=0
# No brand probes on this machine's home network: the test camera is there.
export CAMSTEAD_BRAND_SCAN=off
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
state() { curl -sS "$CTL/qa/state"; }
alarm() { curl -sS -X POST "$CTL/qa/alarm?channel=0&event=$1&status=$2" > /dev/null; }
wait_for() { # wait_for <seconds> <command…>
  local until=$((SECONDS + $1)); shift
  while ((SECONDS < until)); do "$@" && return 0; sleep 0.5; done
  return 1
}
online() { [ "$(hub GET "/v1/cameras/$1" | jq -r .status)" = online ]; }
say "DVRIP QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80) (and the working tree)"
if (exec 3<>/dev/tcp/127.0.0.1/34567) 2>/dev/null; then
  say "something already listens on 127.0.0.1:34567; stop it first"
  exit 1
fi

# 1. The pictures: mediamtx and three ffmpeg test patterns.
printf 'logLevel: warn\nrtspAddress: :%s\nrtpAddress: :18716\nrtcpAddress: :18717\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\napi: no\nmetrics: no\npprof: no\nplayback: no\npaths:\n  all_others:\n' "$MTX" > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 4
ffmpeg -nostdin -loglevel error -re -f lavfi -i testsrc2=size=1280x720:rate=15 -c:v libx264 -preset ultrafast -tune zerolatency \
  -g 15 -keyint_min 15 -sc_threshold 0 -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$MTX/xm_main" > "$PRIV/ffmpeg-main.log" 2>&1 &
pids+=($!)
ffmpeg -nostdin -loglevel error -re -f lavfi -i testsrc2=size=1280x720:rate=15 -c:v libx265 -preset ultrafast -tune zerolatency \
  -x265-params "keyint=15:min-keyint=15:scenecut=0:open-gop=0:bframes=0:repeat-headers=1:log-level=error" \
  -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$MTX/xm_main265" > "$PRIV/ffmpeg-main265.log" 2>&1 &
pids+=($!)
ffmpeg -nostdin -loglevel error -re -f lavfi -i testsrc2=size=640x360:rate=10 -c:v libx264 -preset ultrafast -tune zerolatency \
  -g 10 -keyint_min 10 -sc_threshold 0 -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$MTX/xm_sub" > "$PRIV/ffmpeg-sub.log" 2>&1 &
pids+=($!)
# The camera's OPSNAP picture: a still of the same pattern.
ffmpeg -nostdin -loglevel error -f lavfi -i testsrc2=size=704x576 -frames:v 1 -y "$PRIV/snap.jpg"

# 2. The fake devices (a camera on 34567, a 4-channel kit on 34568) and a fresh hub.
cd "$ROOT/hub" || exit 1
cargo build -q -p camstead-hub -p camstead-dvrip --examples --bins || exit 1
target/debug/examples/fake_dvrip --port 34567 --rtsp-port 18712 --upstream "$MTX" --control 18711 --password "$PASS" \
  --main-codec H.265 --alive 2 --snapshot "$PRIV/snap.jpg" > "$PRIV/fake.log" 2>&1 &
pids+=($!)
target/debug/examples/fake_dvrip --port 34568 --rtsp-port 18732 --upstream "$MTX" --control 18731 --password "$PASS" \
  --channels 4 > "$PRIV/fake-kit.log" 2>&1 &
pids+=($!)
RUST_LOG=info,str0m=warn,camstead_dvrip=debug target/debug/camstead-hub --data-dir "$PRIV/hub" --no-cloud \
  --port "$PORT" --udp-port "$UDP" --dev-http "127.0.0.1:$DEV" run > "$PRIV/hub.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
link=$(target/debug/camstead-hub --data-dir "$PRIV/hub" --port "$PORT" pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
pcode=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(hub POST /v1/pair "{\"code\":\"$pcode\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | jq -r .token)
check "the owner paired" test -n "$owner" -a "$owner" != null
hub PUT /v1/storage/target '{"target":{"kind":"hub"},"retentionDays":30,"hubDays":2,"whenFull":"delete_oldest","keepFreePercent":1}' > /dev/null
for p in xm_main xm_main265 xm_sub; do
  say "test pattern $p: $(ffprobe -v error -rtsp_transport tcp -show_entries stream=codec_name,width,height -of csv=p=0 "rtsp://127.0.0.1:$MTX/$p" | tr '\n' ' ')"
done

# 3. Through the `xiongmai` preset after a wrong password (tried once, then held).
add() { # password
  hub POST /v1/cameras "{\"preset\":\"xiongmai\",\"host\":\"127.0.0.1\",\"username\":\"admin\",\"password\":\"$1\",\"channel\":1,\"name\":\"Porch\"}"
}
for try in 1 2; do say "wrong password, try $try: $(add not-the-password | jq -c .error)"; done
failed=$(state | jq .failedLogins)
check "a wrong password reached the device once, not twice (failed logins: $failed)" test "$failed" = 1
cam_json=$(add "$PASS")
cam=$(echo "$cam_json" | jq -r .id)
say "added: $(echo "$cam_json" | jq -c '{brand, model, firmware, streams: [.streams[] | {id, codec, width, height}], ptz: .capabilities.ptz, snapshot: .capabilities.snapshot, codecSwitch: .capabilities.codecSwitch, detections: .capabilities.detections}')"
check "the preset added it with the DVRIP driver (brand xiongmai)" test "$(echo "$cam_json" | jq -r .brand)" = xiongmai
check "it came online" wait_for 30 online "$cam"
check "the device was asked for its alarms once" wait_for 10 sh -c "curl -sS '$CTL/qa/state' | jq -e '.guards == 1 and .guardedSessions == 1' > /dev/null"
check "nothing reached the device before a login (beforeLogin $(state | jq .beforeLogin))" test "$(state | jq .beforeLogin)" = 0
check "keepalives every 2 s hold one session" wait_for 15 sh -c "curl -sS '$CTL/qa/state' | jq -e '.keepalives >= 3 and .openSessions == 1' > /dev/null"
stored=$(sqlite3 "$PRIV/hub/hub.db" "select info_json from cameras where id = '$cam'" 2>/dev/null)
check "the stored camera holds no password" sh -c "! printf '%s' '$stored' | grep -q '$PASS'"

# 4. Live frames in headless Chrome (the console's soak viewer, sub), and
#    main through live_probe (H.265 now).
CHROME_TMP=$(mktemp -d /dev/shm/csxm.XXXXXX)
TMPDIR=$CHROME_TMP google-chrome-stable --headless=new --disable-gpu --no-first-run --user-data-dir="$CHROME_TMP/chrome" \
  --autoplay-policy=no-user-gesture-required "http://127.0.0.1:$DEV/?soak=sub&seconds=12&camera=$cam" > "$PRIV/chrome.log" 2>&1 &
chrome=$!
pids+=($chrome)
for _ in $(seq 1 60); do log | grep -q '"soak":"sub",.*"done":true' && break; sleep 1; done
kill "$chrome" 2>/dev/null
sleep 1; rm -rf "$CHROME_TMP" 2>/dev/null
last=$(log | grep -o 'report={"soak":"sub","camera":"[^"]*","second":[^}]*}' | tail -1)
say "live sub (headless Chrome, WebRTC): ${last:-no report}"
frames=$(printf '%s' "${last#report=}" | jq -r '.frames // 0' 2>/dev/null || echo 0)
check "live frames reached the WebRTC viewer ($frames)" test "${frames:-0}" -gt 50
main_before=$(target/debug/examples/live_probe "$API" "$owner" "$cam" main 5 both 2>&1 | tail -2 | tr '\n' ' ')
say "main before the switch (live_probe, H.264 and H.265 offered): $main_before"
check "main played (H.265)" sh -c "printf '%s' '$main_before' | grep -q 'served main in h265' && printf '%s' '$main_before' | grep -Eq '[1-9][0-9]* frames'"
check "the device's RTSP server saw the login in the path, right, for main and sub ($(state | jq -c .rtspGood))" \
  sh -c "curl -sS '$CTL/qa/state' | jq -e '(.rtspGood | index(\"1/0\")) and (.rtspGood | index(\"1/1\")) and .rtspRefused == 0' > /dev/null"

# 5. Alarms: a motion and a person, Start then Stop.
kinds() { hub GET "/v1/events?cameraId=$cam" | jq -r '[.events[].kind] | sort | unique | join(",")'; }
has_kind() { kinds | tr ',' '\n' | grep -qx "$1"; }
alarm VideoMotion Start; sleep 2; alarm VideoMotion Stop
check "a VideoMotion alarm became a motion event" wait_for 10 has_kind motion
alarm HumanDetect Start; sleep 3; alarm HumanDetect Stop
check "a HumanDetect alarm became a person event" wait_for 10 has_kind person
alarm VideoBlind Start
say "events: $(hub GET "/v1/events?cameraId=$cam" | jq -c '[.events[] | {kind, startedAt, endedAt}] | .[:4]')"

# 6. A PTZ preset round trip through the hub's API, a move and its stop.
p=$(hub POST "/v1/cameras/$cam/ptz/presets" '{"name":"Gate"}')
pid=$(echo "$p" | jq -r .id)
say "preset saved: $(echo "$p" | jq -c .)"
r=$(hub PATCH "/v1/cameras/$cam/ptz/presets/$pid" '{"name":"Front gate"}')
say "renamed: $(echo "$r" | jq -c .)"
check "the preset reads back renamed" test "$(hub GET "/v1/cameras/$cam/ptz/presets" | jq -r ".presets[] | select(.id == $pid) | .name")" = "Front gate"
check "the device keeps the name" test "$(state | jq -r ".presets[] | select(.id == $pid) | .name")" = "Front gate"
check "going to it answers 204" test "$(code_of POST "/v1/cameras/$cam/ptz" "{\"action\":\"preset\",\"preset\":$pid}")" = 204
check "the device was sent GotoPreset $pid" sh -c "curl -sS '$CTL/qa/state' | jq -e '.ptz | index(\"GotoPreset 0 $pid 4\")' > /dev/null"
check "a move and its stop answer 204" test "$(code_of POST "/v1/cameras/$cam/ptz" '{"action":"move","direction":"left","speed":32}')$(code_of POST "/v1/cameras/$cam/ptz" '{"action":"stop"}')" = 204204
check "deleting it answers 204" test "$(code_of DELETE "/v1/cameras/$cam/ptz/presets/$pid")" = 204
check "the device has no preset left" test "$(state | jq '.presets | length')" = 0
say "PTZ sent: $(state | jq -c .ptz)"

# 7. The owner switches main from H.265 to H.264 (ADR 0051), read back; the
#    hub reads the camera again, and main plays H.264.
check "capabilities say it can switch" test "$(hub GET "/v1/cameras/$cam" | jq -r .capabilities.codecSwitch)" = true
say "codec: $(hub GET "/v1/cameras/$cam/codec" | jq -c .)"
r=$(hub PUT "/v1/cameras/$cam/codec" '{"codec":"h264"}')
say "switched: $(echo "$r" | jq -c .)"
check "the encoders read back H.264" test "$(echo "$r" | jq -r '[.encoders[] | select(.codec == "h265")] | length')" = 0
check "the device's main is H.264 now" test "$(state | jq -r .mainCodec)" = H.264
no_switch() { [ "$(hub GET "/v1/cameras/$cam" | jq -r '.capabilities.codecSwitch // false')" = false ]; }
check "the hub read the camera again: nothing left to switch" wait_for 20 no_switch
main_h264() { [ "$(hub GET "/v1/cameras/$cam" | jq -r '.streams[] | select(.id == "main") | .codec')" = h264 ]; }
check "the hub says main is H.264 (the stream came back on the new encoder)" wait_for 30 main_h264
main_after=$(target/debug/examples/live_probe "$API" "$owner" "$cam" main 5 h264 2>&1 | tail -2 | tr '\n' ' ')
say "main after the switch (live_probe, H.264 only): $main_after"
check "main plays H.264 to a viewer that takes only H.264" sh -c "printf '%s' '$main_after' | grep -q 'served main in h264' && printf '%s' '$main_after' | grep -Eq '[1-9][0-9]* frames'"

# 8. A snapshot (OPSNAP, three packets).
http=$(curl -ksS -o "$PRIV/snapshot.jpg" -w '%{http_code} %{content_type} %{size_download}' "$API/v1/cameras/$cam/snapshot?stream=sub" -H "Authorization: Bearer $owner")
say "snapshot: $http ($(file -b "$PRIV/snapshot.jpg" | cut -d, -f1))"
check "the snapshot is a JPEG" sh -c "file -b '$PRIV/snapshot.jpg' | grep -q JPEG"
check "it is the camera's picture byte for byte (OPSNAP in three packets, joined)" cmp -s "$PRIV/snapshot.jpg" "$PRIV/snap.jpg"

# 9. The device drops every session: the hub logs in again, asks for alarms
#    again, events go on.
before=$(state)
curl -sS -X POST "$CTL/qa/drop" > /dev/null
check "the hub logged in again and asked for alarms again" wait_for 20 sh -c "curl -sS '$CTL/qa/state' | jq -e '.goodLogins > $(echo "$before" | jq .goodLogins) and .guards > $(echo "$before" | jq .guards) and .guardedSessions == 1' > /dev/null"
people() { hub GET "/v1/events?cameraId=$cam" | jq '[.events[] | select(.kind == "person")] | length'; }
n=$(people)
alarm HumanDetect Start; sleep 2; alarm HumanDetect Stop
more() { (($(people) > n)); }
check "a person after the reconnect is an event too" wait_for 10 more

# 10. A 4-channel kit: choose_channel, then channel 2 added and playing.
r=$(hub POST /v1/cameras "{\"brand\":\"xiongmai\",\"host\":\"127.0.0.1:34568\",\"username\":\"admin\",\"password\":\"$PASS\"}")
say "the kit without a channel: $(echo "$r" | jq -c '{code: .error.code, channels: [.error.device.channels[]? | {channel, name, online}]}')"
check "the kit answered choose_channel with 4 channels" test "$(echo "$r" | jq -r '.error.code + " " + (.error.device.channels | length | tostring)')" = "choose_channel 4"
r=$(hub POST /v1/cameras "{\"brand\":\"xiongmai\",\"host\":\"127.0.0.1:34568\",\"username\":\"admin\",\"password\":\"$PASS\",\"channel\":1}")
kitcam=$(echo "$r" | jq -r .id)
say "the kit's channel 2: $(echo "$r" | jq -c '{name, brand, model, streams: [.streams[] | {id, codec}]}')"
check "its channel 2 was added" test "$(echo "$r" | jq -r .name)" = CAM02
check "it came online" wait_for 30 online "$kitcam"
kit_live=$(target/debug/examples/live_probe "$API" "$owner" "$kitcam" sub 4 both 2>&1 | tail -1)
say "the kit's channel 2, sub (live_probe): $kit_live"
check "the kit's channel 2 plays" sh -c "printf '%s' '$kit_live' | grep -Eq '[1-9][0-9]* frames'"
check "the kit's RTSP server saw channel=2" sh -c "curl -sS '$KIT/qa/state' | jq -e '.rtspGood | index(\"2/1\")' > /dev/null"

# 11. Removing the camera logs out of the device.
logouts=$(state | jq .logouts)
check "removing the camera answers 204" test "$(code_of DELETE "/v1/cameras/$cam")" = 204
check "and logs out of the device" wait_for 10 sh -c "curl -sS '$CTL/qa/state' | jq -e '.logouts > $logouts and .openSessions == 0' > /dev/null"

# 12. What the device and the log saw.
s=$(state)
say "the device: $(echo "$s" | jq -c '{connections, goodLogins, failedLogins, beforeLogin, logouts, keepalives, guards, snaps, mainCodec, subCodec, rtspGood, rtspRefused}')"
check "still one failed login in all" test "$(echo "$s" | jq .failedLogins)" = 1
check "no password in the hub log" sh -c "! grep -q -e '$PASS' -e not-the-password '$PRIV/hub.log'"
check "the hub logged the tampering alarm" sh -c "sed 's/\x1b\[[0-9;]*m//g' '$PRIV/hub.log' | grep -q 'VideoBlind'"
log | grep -E "DVRIP|Xiongmai|refused the login" | grep -vE "DEBUG" | sed -E 's/^\S+\s+//' | head -14 | tee -a "$OUT/results.txt"
say "-- $fails failed"
exit $((fails > 0))
