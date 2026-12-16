#!/usr/bin/env bash
# Frigate as a camera source (ADR 0077), end to end on this machine, from
# the repo root:
#   nix develop .#rust -c docs/qa/2026-10-23-bridges/frigate_qa.sh <out>
#
# No Frigate: camstead-frigate's fake (`fake_frigate`, on HTTPS with its
# own certificate as Frigate's 8971: the login and its JWT, the config,
# pictures, the WebSocket) and mediamtx as go2rtc's restream, its logins
# checked by the fake (go2rtc's RTSP login, read by the hub from the
# config). Test patterns at front_door (H.264, an AAC tone),
# front_door_sub (a smaller H.264, AAC) and yard (H.264, G.711 µ-law). A
# fresh hub: a wrong password twice (one reaches Frigate), the cameras as
# channels (one without a restream and one off refused), the front door
# and the yard added and online, 20 s soaks with sound in headless Chrome,
# a person, a car and motion from the WebSocket (one for both cameras), a
# snapshot, the WebSocket dropped and back, nothing secret in the log or
# database.
#
# Ports: the fake 19750, mediamtx 19751 (RTP 19752, RTCP 19753), hub 19755
# (UDP 19756, console 19757).
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
QA=$ROOT/docs/qa/2026-10-23-bridges
PRIV=$QA/private/frigate
rm -rf "$PRIV"
mkdir -p "$PRIV/mediamtx" "$OUT"
OUT=$(cd "$OUT" && pwd)
FAKE=19750 RTSP=19751 PORT=19755 UDP=19756 DEV=19757
export CARGO_INCREMENTAL=0 CAMSTEAD_BRAND_SCAN=off
# shellcheck source=lib.sh
. "$QA/lib.sh"
say "Frigate QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80) (and the working tree)"
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --bin camstead-hub --example live_probe &&
  cargo build -q -p camstead-frigate --features fake --example fake_frigate) || exit 1

PASS="qa-frigate-$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n')"
RTSP_PASS="qa-go2rtc-$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n')"
"$ROOT/hub/target/debug/examples/fake_frigate" --port "$FAKE" --rtsp-port "$RTSP" --password "$PASS" \
  --rtsp-password "$RTSP_PASS" --tls > "$PRIV/fake.log" 2>&1 &
pids+=($!)
FAKE_URL=https://127.0.0.1:$FAKE
for _ in $(seq 1 40); do curl -ks -o /dev/null "$FAKE_URL/_fake/state" && break; sleep 0.25; done
state() { curl -ksS "$FAKE_URL/_fake/state"; }
fake() { curl -ksS -X POST "$FAKE_URL$1" ${2:+-H 'content-type: application/json' -d "$2"} > /dev/null; }

# go2rtc's restream: mediamtx, its logins checked by the fake.
printf 'logLevel: warn\nrtspAddress: :%s\nrtpAddress: :19752\nrtcpAddress: :19753\nauthMethod: http\nauthHTTPAddress: http://127.0.0.1:%s/_fake/rtsp-auth\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\napi: no\nmetrics: no\npprof: no\nplayback: no\npaths:\n  all_others:\n' \
  "$RTSP" "$((FAKE + 9))" > "$PRIV/mediamtx/mediamtx.yml"
# mediamtx's HTTP auth can't trust the fake's own certificate: socat
# relays it from plain HTTP on 19759 to the fake's TLS.
socat TCP-LISTEN:$((FAKE + 9)),bind=127.0.0.1,fork,reuseaddr OPENSSL:127.0.0.1:$FAKE,verify=0 > "$PRIV/socat.log" 2>&1 &
pids+=($!)
(cd "$PRIV/mediamtx" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 4
pattern() { # path size tone audio-codec rate
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=$2:rate=10" -f lavfi -i "sine=frequency=$3:sample_rate=$5" \
    -c:v libx264 -preset ultrafast -tune zerolatency -g 10 -keyint_min 10 -sc_threshold 0 -pix_fmt yuv420p \
    -c:a "$4" -ar "$5" -ac 1 -f rtsp "rtsp://127.0.0.1:$RTSP/$1" > "$PRIV/ffmpeg-$1.log" 2>&1 &
  pids+=($!)
}
pattern front_door 1280x720 600 aac 16000
pattern front_door_sub 640x360 600 aac 16000
pattern yard 896x512 900 pcm_mulaw 8000
sleep 3

HUB_LOG=info,str0m=warn,camstead_frigate=debug start_hub
login() { jq -cn --arg h "127.0.0.1:$FAKE" --arg p "$1" --argjson extra "$2" '{host:$h, username:"viewer", password:$p} + $extra'; }
for try in 1 2; do
  say "a wrong password, try $try: $(add "$(login not-the-password '{"preset":"frigate"}')" | jq -c .error)"
done
check "a wrong password reached Frigate once, not twice (refused: $(state | jq .refused))" test "$(state | jq .refused)" = 1
r=$(add "$(login "$PASS" '{"preset":"frigate"}')")
say "Frigate's cameras: $(jq -c '.error.device | {kind, name, model, channels: [.channels[] | {channel, name, online, detections: .capabilities.detections}]}' <<< "$r")"
check "the preset answers choose_channel with its four cameras" test "$(jq -r '.error.code + " " + (.error.device.channels | length | tostring)' <<< "$r")" = "choose_channel 4"
garage=$(add "$(login "$PASS" '{"brand":"frigate","channel":2}')")
attic=$(add "$(login "$PASS" '{"brand":"frigate","channel":0}')")
say "the garage (no restream): $(jq -c .error <<< "$garage"); the attic (off): $(jq -c .error <<< "$attic")"
check "a camera without a restream, and one turned off, are refused" test "$(jq -r .error.code <<< "$garage")$(jq -r .error.code <<< "$attic")" = unsupportedunsupported
door=$(add "$(login "$PASS" '{"brand":"frigate","channel":1}')")
yard=$(add "$(login "$PASS" '{"brand":"frigate","channel":3}')")
c1=$(jq -r .id <<< "$door") c2=$(jq -r .id <<< "$yard")
for j in "$door" "$yard"; do
  say "added: $(jq -c 'if .error then {error} else {name, brand, host, streams: [.streams[] | {id, codec, width, height}], detections: .capabilities.detections, audio: .capabilities.audio} end' <<< "$j")"
done
check "both added with the frigate driver" test "$(jq -r .brand <<< "$door")$(jq -r .brand <<< "$yard")" = frigatefrigate
check "the front door's main and sub are its two restreams" test "$(jq -c '[.streams[] | .width]' <<< "$door")" = "[1280,640]"
check "the front door came online" wait_for 30 online "$c1"
check "the yard came online" wait_for 30 online "$c2"
soak_check "the front door (H.264, AAC)" "$c1"
soak_check "the yard (H.264, G.711 µ-law)" "$c2"
s=$(state)
say "the fake: $(jq -c '{logins, refused, configs, socketOpens, socketsOpen, rtspOk, rtspRefused}' <<< "$s")"
check "every restream login was go2rtc's (none refused)" test "$(jq '.rtspOk >= 2 and .rtspRefused == 0' <<< "$s")" = true
check "one WebSocket for both cameras" test "$(jq .socketsOpen <<< "$s")" = 1
fake /_fake/event '{"camera":"front_door","label":"person","type":"new"}'
check "a person on the front door became a hub event" wait_for 15 has_kind "$c1" person
fake /_fake/event '{"camera":"front_door","label":"person","type":"end"}'
fake /_fake/event '{"camera":"yard","label":"car","type":"new"}'
check "a car in the yard became a vehicle event" wait_for 15 has_kind "$c2" vehicle
fake /_fake/event '{"camera":"yard","label":"car","type":"end"}'
fake /_fake/motion/front_door/ON
check "the front door's motion became a motion event" wait_for 15 has_kind "$c1" motion
fake /_fake/motion/front_door/OFF
check "the yard's car didn't reach the front door" sh -c "! curl -ksS '$API/v1/events?cameraId=$c1' -H 'Authorization: Bearer $owner' | jq -r '.events[].kind' | grep -qx vehicle"
http=$(curl -ksS -o "$PRIV/snapshot.jpg" -w '%{http_code}' "$API/v1/cameras/$c1/snapshot?stream=main" -H "Authorization: Bearer $owner")
check "a snapshot from latest.jpg (HTTP $http)" sh -c "[ $http = 200 ] && curl -ksS '$FAKE_URL/_fake/state' | jq -e '.snapshots >= 1' > /dev/null"
fake /_fake/drop
check "the WebSocket dropped: the hub opened it again" wait_for 30 sh -c "curl -ksS '$FAKE_URL/_fake/state' | jq -e '.socketOpens >= 2 and .socketsOpen == 1' > /dev/null"
fake /_fake/event '{"camera":"yard","label":"dog","type":"new"}'
check "a dog in the yard after the reconnect became a pet event" wait_for 15 has_kind "$c2" pet
check "still one refused login" test "$(state | jq .refused)" = 1
no_leaks "Frigate" "$PASS" "$RTSP_PASS" not-the-password eyJhbGciOiJIUzI1NiJ9
say ""
say "Frigate QA: $fails failed"
exit $((fails > 0))
