#!/usr/bin/env bash
# The Tapo driver end to end on this machine (ADR 0059, README here), from
# the repo root in `nix develop .#rust`:
#   docs/qa/2026-10-21-tapo/tapo_qa.sh <out dir>
#
# No Tapo device: camstead-tapo's fakes (examples/fake_tapo.rs, which
# includes tests/fake), each on a loopback address of its own, since the
# hub reaches every Tapo device on the same ports (CAMSTEAD_TAPO_PORTS
# moves the API from 443, which needs root):
#   - 127.0.0.2 a wired pan and tilt camera with a Camera Account: its
#     ONVIF (camstead-onvif's fake) and RTSP (mediamtx, a test pattern
#     with A-law sound at /main and /sub);
#   - 127.0.0.3 an H200 hub with a battery camera and a battery doorbell:
#     Tapo's own encrypted stream (the fixtures' test pattern, H.264 and
#     A-law) with deviceId;
#   - 127.0.0.4 a wired camera with the TP-Link password only: Tapo's
#     stream, H.265.
# A fresh hub adds each through the catalog with the TP-Link password, after
# one wrong one (one try, then held); then live frames and sound at a
# headless WebRTC client (the hub console's soak in Chrome), a person over
# ONVIF as an event and its clip (ffprobe), a preset round trip, the white
# light, the hub's cameras through choose_channel, the battery camera's
# picture and its wakes, a doorbell press as a visitor, H.265 through
# tapo:// (live_probe), and no password in the log or the database. Never
# the test camera, never a siren, never GET /v1/discovery.
# Ports: Tapo API 18443, stream 8800, ONVIF 2020, doorbell UDP 20005,
# control 18444 (each on its own address); mediamtx 18614 (RTP
# 18616/18617); hub 18620 (UDP 18621, console 18622).
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(git rev-parse --show-toplevel)
QA=$ROOT/docs/qa/2026-10-21-tapo
PRIV=$QA/private/run
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
MTX=18614 PORT=18620 UDP=18621 DEV=18622
CLOUD=qa-tp-link-pw-2026
API=https://127.0.0.1:$PORT
WIRED=127.0.0.2 HUB=127.0.0.3 H265=127.0.0.4
export CARGO_INCREMENTAL=0
# No brand probes on this machine's home network: the test camera is there.
export CAMSTEAD_BRAND_SCAN=off
export CAMSTEAD_TAPO_PORTS=api=18443,stream=8800,onvif=2020,doorbell=20005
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
state() { curl -sS "http://$1:18444/qa/state"; }
wait_for() { # wait_for <seconds> <command…>
  local until=$((SECONDS + $1)); shift
  while ((SECONDS < until)); do "$@" && return 0; sleep 0.5; done
  return 1
}
online() { [ "$(hub GET "/v1/cameras/$1" | jq -r .status)" = online ]; }
soak() { # camera stream seconds: the hub console's viewer in headless Chrome; its last second's report
  local cam=$1 stream=$2 secs=$3 chrome
  google-chrome-stable --headless=new --disable-gpu --no-first-run --user-data-dir="$PRIV/chrome-$cam-$stream" \
    --autoplay-policy=no-user-gesture-required "http://127.0.0.1:$DEV/?soak=$stream&seconds=$secs&audio=1&camera=$cam" \
    > "$PRIV/chrome-$cam-$stream.log" 2>&1 &
  chrome=$!
  pids+=($chrome)
  sleep $((secs + 10))
  kill "$chrome" 2>/dev/null
  log | sed -n 's/.*dev report report=//p' | grep '"soak"' | grep -v '"done"' |
    jq -c --arg s "$stream" --arg c "$cam" 'select(.soak == $s and .camera == $c)' 2>/dev/null | tail -1
}
plays() { # report: frames, a connection, sound
  [ "$(jq '.frames > 50 and .state == "connected" and .audio.packets > 300' <<< "$1" 2>/dev/null)" = true ]
}
say "Tapo QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80) (and the working tree)"
for a in "$WIRED" "$HUB" "$H265"; do
  if (exec 3<>"/dev/tcp/$a/8800") 2>/dev/null; then say "something already listens on $a:8800; stop it first"; exit 1; fi
done

# 1. The Camera Account's RTSP: mediamtx and a test pattern with A-law sound.
printf 'logLevel: warn\nrtspAddress: :%s\nrtpAddress: :18616\nrtcpAddress: :18617\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\napi: no\nmetrics: no\npprof: no\nplayback: no\npaths:\n  all_others:\n' "$MTX" > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 4
for p in main:1280x720:15 sub:640x360:10; do
  IFS=: read -r path size rate <<< "$p"
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=$size:rate=$rate" -f lavfi -i sine=frequency=440:sample_rate=8000 \
    -c:v libx264 -preset ultrafast -tune zerolatency -g "$rate" -keyint_min "$rate" -sc_threshold 0 -pix_fmt yuv420p \
    -c:a pcm_alaw -ar 8000 -ac 1 -f rtsp "rtsp://127.0.0.1:$MTX/$path" > "$PRIV/ffmpeg-$path.log" 2>&1 &
  pids+=($!)
done
# The battery camera's picture: a still of the pattern.
ffmpeg -nostdin -loglevel error -f lavfi -i testsrc2=size=640x360 -frames:v 1 -y "$PRIV/picture.jpg"

# 2. The fakes and a fresh hub.
cd "$ROOT/hub" || exit 1
cargo build -q -p camstead-hub -p camstead-tapo --examples --bins || exit 1
target/debug/examples/fake_tapo --bind "$WIRED" --password "$CLOUD" --onvif-port 2020 --rtsp "rtsp://127.0.0.1:$MTX" \
  > "$PRIV/fake-wired.log" 2>&1 &
pids+=($!)
target/debug/examples/fake_tapo --bind "$HUB" --hub --password "$CLOUD" --snapshot "$PRIV/picture.jpg" > "$PRIV/fake-hub.log" 2>&1 &
pids+=($!)
target/debug/examples/fake_tapo --bind "$H265" --h265 --password "$CLOUD" --login tpap > "$PRIV/fake-h265.log" 2>&1 &
pids+=($!)
RUST_LOG=info,str0m=warn,camstead_tapo=debug target/debug/camstead-hub --data-dir "$PRIV/hub" --no-cloud \
  --port "$PORT" --udp-port "$UDP" --dev-http "127.0.0.1:$DEV" run > "$PRIV/hub.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
link=$(target/debug/camstead-hub --data-dir "$PRIV/hub" --port "$PORT" pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
pcode=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(hub POST /v1/pair "{\"code\":\"$pcode\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | jq -r .token)
check "the owner paired" test -n "$owner" -a "$owner" != null
say "the Camera Account's pattern: $(ffprobe -v error -rtsp_transport tcp -show_entries stream=codec_name,width,height -of csv=p=0 "rtsp://127.0.0.1:$MTX/sub" | tr '\n' ' ')"
check "the hub took Tapo's moved ports" sh -c "sed 's/\x1b\[[0-9;]*m//g' '$PRIV/hub.log' | grep -q 'Tapo ports moved'"

# 3. The wired camera through the `tapo` preset: a wrong TP-Link password
#    first (one try, then held), then the right one with its Camera Account.
add_wired() { # tp-link password
  hub POST /v1/cameras "{\"preset\":\"tapo\",\"host\":\"$WIRED\",\"username\":\"camstead\",\"password\":\"fake-camera-pw\",\"cloudPassword\":\"$1\",\"name\":\"Porch\"}"
}
for try in 1 2; do say "wrong TP-Link password, try $try: $(add_wired not-the-password | jq -c .error)"; done
s=$(state "$WIRED")
say "the camera saw: $(jq -c '{loginRequests, passwordTries, refusals}' <<< "$s")"
check "the wrong password cost one login (discover and the first step) and nothing made from it" \
  test "$(jq -c '[.loginRequests, .passwordTries]' <<< "$s")" = "[2,0]"
reply=$(add_wired "$CLOUD")
a=$(jq -r .id <<< "$reply")
say "added: $(jq -c '{brand, model, streams: [.streams[] | {id, codec, width, height}], ptz: .capabilities.ptz, light: .capabilities.light, siren: .capabilities.siren, talk: .capabilities.talk, privacy: .capabilities.privacy, detections: .capabilities.detections}' <<< "$reply")"
check "the preset added it with the tapo driver" test "$(jq -r .brand <<< "$reply")" = tapo
check "it came online" wait_for 30 online "$a"
check "its video is the Camera Account's RTSP (ONVIF's links)" sh -c "sqlite3 '$PRIV/hub/hub.db' \"select info_json from cameras where id = '$a'\" | grep -q '\"onvif\"'"

# 4. Live view at a headless WebRTC client, with sound.
r=$(soak "$a" sub 15)
say "the wired camera's sub, the last second: $(jq -c '{second, frames, state, audio: (.audio | {packets, samples})}' <<< "$r" 2>/dev/null)"
check "live frames and sound reach the WebRTC viewer" plays "$r"

# 5. A person over ONVIF: an event, and its clip.
curl -sS -X POST "http://$WIRED:18444/qa/person?seconds=4" > /dev/null
person() { hub GET "/v1/events?cameraId=$a" | jq -e '[.events[] | select(.kind == "person")] | length > 0' > /dev/null; }
check "a person over ONVIF became a person event" wait_for 15 person
done_clip() { hub GET "/v1/clips?cameraId=$a" | jq -e '[.clips[] | select(.recording == false and .durationMs > 2000)] | length > 0' > /dev/null; }
check "and a clip (finished)" wait_for 40 done_clip
clip=$(hub GET "/v1/clips?cameraId=$a" | jq -r '[.clips[] | select(.recording == false)][0].id')
curl -ksS -o "$PRIV/clip.mp4" "$API/v1/clips/$clip" -H "Authorization: Bearer $owner"
probe=$(ffprobe -v error -show_entries stream=codec_name,width,height:format=duration -of compact=p=0 "$PRIV/clip.mp4" | tr '\n' ' ')
say "the clip: $probe"
check "the clip has the picture and the sound" sh -c "printf '%s' '$probe' | grep -q 'codec_name=h264' && printf '%s' '$probe' | grep -q 'codec_name=pcm_alaw'"

# 6. A preset round trip and the white light, over the local API.
p=$(hub POST "/v1/cameras/$a/ptz/presets" '{"name":"Gate"}')
pid=$(jq -r .id <<< "$p")
say "preset saved: $(jq -c . <<< "$p")"
check "the camera keeps it" test "$(state "$WIRED" | jq -r ".presets[] | select(.id == $pid) | .name")" = Gate
check "going to it answers 204" test "$(code_of POST "/v1/cameras/$a/ptz" "{\"action\":\"preset\",\"preset\":$pid}")" = 204
check "deleting it answers 204" test "$(code_of DELETE "/v1/cameras/$a/ptz/presets/$pid")" = 204
check "only Door is left" test "$(state "$WIRED" | jq -c '[.presets[].name]')" = '["Door"]'
check "a move and its stop answer 204" test "$(code_of POST "/v1/cameras/$a/ptz" '{"action":"move","direction":"left"}')$(code_of POST "/v1/cameras/$a/ptz" '{"action":"stop"}')" = 204204
say "steps the camera took: $(state "$WIRED" | jq .moves)"
light=$(hub PUT "/v1/cameras/$a/light" '{"on":true}')
check "the white light on, read back ($(jq -c . <<< "$light"))" test "$(state "$WIRED" | jq .light.device)" = true
hub PUT "/v1/cameras/$a/light" '{"on":false}' > /dev/null

# 7. The H200: its cameras through choose_channel, the battery camera added.
r=$(hub POST /v1/cameras "{\"preset\":\"tapo-battery\",\"host\":\"$HUB\",\"username\":\"admin\",\"password\":\"\",\"cloudPassword\":\"$CLOUD\"}")
say "the hub without a channel: $(jq -c '{code: .error.code, channels: [.error.device.channels[]? | {channel, name, model}]}' <<< "$r")"
check "the hub answered choose_channel with 2 cameras" test "$(jq -r '.error.code + " " + (.error.device.channels | length | tostring)' <<< "$r")" = "choose_channel 2"
r=$(hub POST /v1/cameras "{\"brand\":\"tapo\",\"host\":\"$HUB\",\"username\":\"admin\",\"password\":\"\",\"channel\":0,\"cloudPassword\":\"$CLOUD\"}")
b=$(jq -r .id <<< "$r")
say "its camera 1: $(jq -c '{name, brand, model, battery: .capabilities.battery, streams: [.streams[] | {id, codec}]}' <<< "$r")"
check "the battery camera was added" test "$(jq -r .capabilities.battery <<< "$r")" = true
check "it came online (its hub answers for it)" wait_for 40 online "$b"
wakes() { state "$HUB" | jq '.wakes["FAKE-TAPO-CHILD-0001"] // 0'; }
w0=$(wakes)
sleep 35
check "nothing woke it while nobody watched (wakes $w0, then $(wakes))" test "$(wakes)" = "$w0"
r=$(soak "$b" sub 15)
say "the battery camera's sub, the last second: $(jq -c '{second, frames, state, audio: (.audio | {packets, samples})}' <<< "$r" 2>/dev/null)"
check "live frames and sound through the hub's encrypted stream" plays "$r"
http=$(curl -ksS -o "$PRIV/battery.jpg" -w '%{http_code}' "$API/v1/cameras/$b/snapshot" -H "Authorization: Bearer $owner")
check "its picture is the camera's, byte for byte (HTTP $http)" cmp -s "$PRIV/battery.jpg" "$PRIV/picture.jpg"
say "the hub's device: $(state "$HUB" | jq -c '{loginRequests, passwordTries, streamLogins, previews, pictures, wakes, childCalls}')"

# 8. The hub's doorbell: a press is a visitor.
r=$(hub POST /v1/cameras "{\"brand\":\"tapo\",\"host\":\"$HUB\",\"username\":\"admin\",\"password\":\"\",\"channel\":1,\"cloudPassword\":\"$CLOUD\"}")
d=$(jq -r .id <<< "$r")
check "the doorbell was added" test "$(jq -c .capabilities.detections <<< "$r")" = '["visitor"]'
check "it came online" wait_for 40 online "$d"
sleep 2
curl -sS -X POST "http://$HUB:18444/qa/ring" > /dev/null
visitor() { hub GET "/v1/events?cameraId=$d" | jq -e '[.events[] | select(.kind == "visitor")] | length > 0' > /dev/null; }
check "a press became a visitor event" wait_for 15 visitor

# 9. A wired camera with the TP-Link password alone: Tapo's own stream, H.265, TPAP's login.
r=$(hub POST /v1/cameras "{\"preset\":\"tapo\",\"host\":\"$H265\",\"username\":\"admin\",\"password\":\"\",\"cloudPassword\":\"$CLOUD\",\"name\":\"Garage\"}")
c=$(jq -r .id <<< "$r")
say "added: $(jq -c '{brand, streams: [.streams[] | {id, codec}]}' <<< "$r")"
check "main says H.265" test "$(jq -r '.streams[] | select(.id == "main") | .codec' <<< "$r")" = h265
check "it came online" wait_for 30 online "$c"
probe=$(target/debug/examples/live_probe "$API" "$owner" "$c" main 5 both 2>&1 | tail -2 | tr '\n' ' ')
say "main through tapo:// (live_probe, H.264 and H.265 offered): $probe"
check "main played H.265" sh -c "printf '%s' '$probe' | grep -q 'served main in h265' && printf '%s' '$probe' | grep -Eq '[1-9][0-9]* frames'"
check "its login was TPAP's" sh -c "sqlite3 '$PRIV/hub/hub.db' \"select info_json from cameras where id = '$c'\" | grep -q '\"login\":\"tpap\"'"

# 10. What the devices and the hub kept.
for x in "$WIRED" "$HUB" "$H265"; do say "$x: $(state "$x" | jq -c '{loginRequests, passwordTries, refusals, streamLogins, streamRefusals, previews}')"; done
check "no password in the hub log" sh -c "! grep -q -e '$CLOUD' -e not-the-password -e fake-camera-pw '$PRIV/hub.log'"
check "the database keeps no password in a camera's details" sh -c "! sqlite3 '$PRIV/hub/hub.db' 'select info_json from cameras' | grep -q -e '$CLOUD' -e fake-camera-pw"
check "it keeps the TP-Link password beside each camera" test "$(sqlite3 "$PRIV/hub/hub.db" "select count(*) from cameras where cloud_password = '$CLOUD'")" = 4
log | grep -E "Tapo|tapo" | grep -vE "DEBUG" | sed -E 's/^\S+\s+//' | sort -u | head -12 | tee -a "$OUT/results.txt"
say "-- $fails failed"
exit $((fails > 0))
