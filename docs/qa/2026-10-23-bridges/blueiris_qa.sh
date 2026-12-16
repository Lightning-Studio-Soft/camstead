#!/usr/bin/env bash
# Blue Iris as a camera source (ADR 0078), end to end on this machine, from
# the repo root:
#   nix develop .#rust -c docs/qa/2026-10-23-bridges/blueiris_qa.sh <out>
#
# No Blue Iris: camstead-blueiris's fake (`fake_blueiris`: the JSON
# interface's two-step login, camlist with a group and its cycle, alerts
# with AI memos, pictures, PTZ, an auto-ban after five wrong logins) and
# mediamtx as Blue Iris's RTSP server, behind the same Blue Iris user with
# a Digest login (the hub told its port with CAMSTEAD_BLUEIRIS_RTSP_PORT:
# Blue Iris serves RTSP on its web port, the fake can't). Test patterns at
# door (H.264, an AAC tone) and drive (H.264, AAC). A fresh hub: a wrong
# password twice (one reaches Blue Iris, no ban), the cameras as channels
# (the disabled one refused), both added and online, 20 s soaks with sound
# in headless Chrome, motion and an AI alert (a person, a car) as events,
# a snapshot, a PTZ preset, an ended session opened again, a real
# User-Agent on every request, nothing secret in the log or database.
#
# Ports: the fake 19770, mediamtx 19771 (RTP 19772, RTCP 19773), hub 19775
# (UDP 19776, console 19777).
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
QA=$ROOT/docs/qa/2026-10-23-bridges
PRIV=$QA/private/blueiris
rm -rf "$PRIV"
mkdir -p "$PRIV/mediamtx" "$OUT"
OUT=$(cd "$OUT" && pwd)
FAKE=19770 RTSP=19771 PORT=19775 UDP=19776 DEV=19777
export CARGO_INCREMENTAL=0 CAMSTEAD_BRAND_SCAN=off CAMSTEAD_BLUEIRIS_RTSP_PORT=19771
# shellcheck source=lib.sh
. "$QA/lib.sh"
say "Blue Iris QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80) (and the working tree)"
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --bin camstead-hub &&
  cargo build -q -p camstead-blueiris --features fake --example fake_blueiris) || exit 1

PASS="qa-bi-$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n')"
"$ROOT/hub/target/debug/examples/fake_blueiris" --port "$FAKE" --password "$PASS" > "$PRIV/fake.log" 2>&1 &
pids+=($!)
FAKE_URL=http://127.0.0.1:$FAKE
for _ in $(seq 1 40); do curl -s -o /dev/null "$FAKE_URL/_fake/state" && break; sleep 0.25; done
state() { curl -sS "$FAKE_URL/_fake/state"; }

{
  printf 'logLevel: warn\nrtspAddress: :%s\nrtpAddress: :19772\nrtcpAddress: :19773\n' "$RTSP"
  printf 'rtspAuthMethods: [digest]\nauthMethod: internal\nauthInternalUsers:\n'
  printf '  - user: any\n    ips: ["127.0.0.1/32"]\n    permissions:\n      - action: publish\n'
  printf '  - user: camstead\n    pass: %s\n    permissions:\n      - action: read\n' "$PASS"
  printf 'rtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\napi: no\nmetrics: no\npprof: no\nplayback: no\npaths:\n  all_others:\n'
} > "$PRIV/mediamtx/mediamtx.yml"
(cd "$PRIV/mediamtx" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 4
for p in "door 1920x1080 600" "drive 1280x720 900"; do
  set -- $p
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=$2:rate=10" -f lavfi -i "sine=frequency=$3:sample_rate=16000" \
    -c:v libx264 -preset ultrafast -tune zerolatency -g 10 -keyint_min 10 -sc_threshold 0 -pix_fmt yuv420p \
    -c:a aac -b:a 32k -ar 16000 -ac 1 -f rtsp "rtsp://127.0.0.1:$RTSP/$1" > "$PRIV/ffmpeg-$1.log" 2>&1 &
  pids+=($!)
done
sleep 3

HUB_LOG=info,str0m=warn,camstead_blueiris=debug start_hub
login() { jq -cn --arg h "127.0.0.1:$FAKE" --arg p "$1" --argjson extra "$2" '{host:$h, username:"camstead", password:$p} + $extra'; }
for try in 1 2; do
  say "a wrong password, try $try: $(add "$(login not-the-password '{"preset":"blue-iris"}')" | jq -c .error)"
done
check "a wrong password reached Blue Iris once, not twice, and no ban (refused: $(state | jq .refused))" test "$(state | jq -c '[.refused, .banned]')" = "[1,false]"
r=$(add "$(login "$PASS" '{"preset":"blue-iris"}')")
say "Blue Iris's cameras: $(jq -c '.error.device | {kind, name, channels: [.channels[] | {channel, name, online}]}' <<< "$r")"
check "the preset answers choose_channel with its three cameras (no group, no cycle)" test "$(jq -r '.error.code + " " + (.error.device.channels | length | tostring)' <<< "$r")" = "choose_channel 3"
garage=$(add "$(login "$PASS" '{"brand":"blueiris","channel":2}')")
check "the disabled camera is refused ($(jq -c .error.message <<< "$garage"))" test "$(jq -r .error.code <<< "$garage")" = unsupported
door=$(add "$(login "$PASS" '{"brand":"blueiris","channel":0}')")
drive=$(add "$(login "$PASS" '{"brand":"blueiris","channel":1}')")
c1=$(jq -r .id <<< "$door") c2=$(jq -r .id <<< "$drive")
for j in "$door" "$drive"; do
  say "added: $(jq -c 'if .error then {error} else {name, brand, host, streams: [.streams[] | {id, codec, width, height}], audio: .capabilities.audio} end' <<< "$j")"
done
check "both added with the blueiris driver" test "$(jq -r .brand <<< "$door")$(jq -r .brand <<< "$drive")" = blueirisblueiris
check "the front door came online" wait_for 30 online "$c1"
check "the driveway came online" wait_for 30 online "$c2"
soak_check "the front door (Blue Iris's RTSP, Digest)" "$c1"
soak_check "the driveway" "$c2"
curl -sS -X POST "$FAKE_URL/_fake/motion/door/on" > /dev/null
check "the front door's motion became a hub event" wait_for 15 has_kind "$c1" motion
curl -sS -X POST "$FAKE_URL/_fake/motion/door/off" > /dev/null
curl -sS -X POST "$FAKE_URL/_fake/alert/drive" --data-binary 'person:87%,car:51%' > /dev/null
check "an AI alert on the driveway became a person event" wait_for 15 has_kind "$c2" person
check "and a vehicle event" wait_for 15 has_kind "$c2" vehicle
check "the driveway's alert didn't reach the front door" sh -c "! curl -ksS '$API/v1/events?cameraId=$c1' -H 'Authorization: Bearer $owner' | jq -r '.events[].kind' | grep -qx person"
http=$(curl -ksS -o "$PRIV/snapshot.jpg" -w '%{http_code}' "$API/v1/cameras/$c1/snapshot?stream=main" -H "Authorization: Bearer $owner")
check "a snapshot from /image (HTTP $http)" sh -c "[ $http = 200 ] && curl -sS '$FAKE_URL/_fake/state' | jq -e '.snapshots >= 1' > /dev/null"
ptz=$(hub POST "/v1/cameras/$c2/ptz" '{"action":"preset","preset":2}')
say "a PTZ preset: $(jq -c . <<< "${ptz:-null}" 2> /dev/null); Blue Iris saw: $(state | jq -c .ptz)"
check "the driveway went to its preset 2 (button 102)" sh -c "curl -sS '$FAKE_URL/_fake/state' | jq -e '.ptz | map(.button) | index(102) != null' > /dev/null"
before=$(state | jq .logins)
curl -sS -X POST "$FAKE_URL/_fake/expire" > /dev/null
curl -sS -X POST "$FAKE_URL/_fake/alert/door" --data-binary 'dog:80%' > /dev/null
check "after Blue Iris ended its sessions, an alert still became an event" wait_for 15 has_kind "$c1" pet
check "logged in again ($(state | jq .logins) logins), no wrong try, no ban, every request with a real User-Agent" \
  test "$(state | jq -c "[.logins > $before, .refused, .banned, .badAgents]")" = "[true,1,false,0]"
no_leaks "Blue Iris" "$PASS" not-the-password
say ""
say "Blue Iris QA: $fails failed"
exit $((fails > 0))
