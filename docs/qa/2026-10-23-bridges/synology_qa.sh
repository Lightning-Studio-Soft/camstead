#!/usr/bin/env bash
# A Synology's Surveillance Station as a camera source (ADR 0076), end to
# end on this machine, from the repo root:
#   nix develop .#rust -c docs/qa/2026-10-23-bridges/synology_qa.sh <out>
#
# No NAS: camstead-synology's fake (`fake_synology`: the Web API, live view
# paths naming the NAS's other address 192.0.2.10 with a new stream key
# each time, recordings; its paths Sms_<id>.unicast, since mediamtx takes
# no `=` in a path) and mediamtx as Surveillance Station's RTSP
# server, each login checked by the fake (mediamtx's HTTP auth: the
# account and a stream key it handed out, still valid). Test patterns at
# Sms_1.unicast (H.264, an AAC tone) and Sms_4.unicast (H.265, G.711
# A-law). A fresh hub: a wrong password twice (one reaches the NAS), the
# cameras as channels, the disabled one refused, both others added and
# online at 127.0.0.1 (not the address the paths name), 20 s soaks with
# sound in headless Chrome, a motion recording as an event, a snapshot,
# the NAS's sessions ended (logged in again, no wrong try), nothing
# secret in the log or database.
#
# Ports: the fake 19740, mediamtx 19741 (RTP 19742, RTCP 19743), hub 19745
# (UDP 19746, console 19747).
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
QA=$ROOT/docs/qa/2026-10-23-bridges
PRIV=$QA/private/synology
rm -rf "$PRIV"
mkdir -p "$PRIV/mediamtx" "$OUT"
OUT=$(cd "$OUT" && pwd)
FAKE=19740 RTSP=19741 PORT=19745 UDP=19746 DEV=19747
export CARGO_INCREMENTAL=0 CAMSTEAD_BRAND_SCAN=off
# shellcheck source=lib.sh
. "$QA/lib.sh"
say "Synology QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80) (and the working tree)"
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --bin camstead-hub --example live_probe &&
  cargo build -q -p camstead-synology --features fake --example fake_synology) || exit 1

PASS="qa-dsm-$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n')"
"$ROOT/hub/target/debug/examples/fake_synology" --port "$FAKE" --rtsp-port "$RTSP" --password "$PASS" --key-ttl 600 --path-form 'Sms_{id}.unicast' \
  > "$PRIV/fake.log" 2>&1 &
pids+=($!)
FAKE_URL=http://127.0.0.1:$FAKE
for _ in $(seq 1 40); do curl -s -o /dev/null "$FAKE_URL/_fake/state" && break; sleep 0.25; done
state() { curl -sS "$FAKE_URL/_fake/state"; }

# Surveillance Station's RTSP: mediamtx, its logins checked by the fake.
printf 'logLevel: warn\nrtspAddress: :%s\nrtpAddress: :19742\nrtcpAddress: :19743\nauthMethod: http\nauthHTTPAddress: %s/_fake/rtsp-auth\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\napi: no\nmetrics: no\npprof: no\nplayback: no\npaths:\n  all_others:\n' \
  "$RTSP" "$FAKE_URL" > "$PRIV/mediamtx/mediamtx.yml"
(cd "$PRIV/mediamtx" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 4
ffmpeg -nostdin -loglevel error -re -f lavfi -i testsrc2=size=896x512:rate=10 -f lavfi -i sine=frequency=600:sample_rate=16000 \
  -c:v libx264 -preset ultrafast -tune zerolatency -g 10 -keyint_min 10 -sc_threshold 0 -pix_fmt yuv420p \
  -c:a aac -b:a 32k -ar 16000 -ac 1 -f rtsp "rtsp://127.0.0.1:$RTSP/Sms_1.unicast" > "$PRIV/ffmpeg1.log" 2>&1 &
pids+=($!)
ffmpeg -nostdin -loglevel error -re -f lavfi -i testsrc2=size=640x360:rate=10 -f lavfi -i sine=frequency=900:sample_rate=8000 \
  -c:v libx265 -preset ultrafast -tune zerolatency -x265-params keyint=10:min-keyint=10:log-level=error -pix_fmt yuv420p \
  -c:a pcm_alaw -ar 8000 -ac 1 -f rtsp "rtsp://127.0.0.1:$RTSP/Sms_4.unicast" > "$PRIV/ffmpeg4.log" 2>&1 &
pids+=($!)
sleep 3

HUB_LOG=info,str0m=warn,camstead_synology=debug start_hub
login() { jq -cn --arg h "127.0.0.1:$FAKE" --arg p "$1" --argjson extra "$2" '{host:$h, username:"camstead", password:$p} + $extra'; }
for try in 1 2; do
  say "a wrong password, try $try: $(add "$(login not-the-password '{"preset":"synology-surveillance"}')" | jq -c .error)"
done
check "a wrong password reached the NAS once, not twice (refused: $(state | jq .refused))" test "$(state | jq .refused)" = 1
r=$(add "$(login "$PASS" '{"preset":"synology-surveillance"}')")
say "Surveillance Station's cameras: $(jq -c '.error.device | {kind, name, model, channels: [.channels[] | {channel, name, online, model}]}' <<< "$r")"
check "the preset answers choose_channel with its three cameras" test "$(jq -r '.error.code + " " + (.error.device.channels | length | tostring)' <<< "$r")" = "choose_channel 3"
drive=$(add "$(login "$PASS" '{"brand":"synology","channel":0}')")
garden=$(add "$(login "$PASS" '{"brand":"synology","channel":1}')")
shed=$(add "$(login "$PASS" '{"brand":"synology","channel":2}')")
c1=$(jq -r .id <<< "$drive") c2=$(jq -r .id <<< "$garden")
for j in "$drive" "$garden"; do
  say "added: $(jq -c 'if .error then {error} else {name, brand, model, host, streams: [.streams[] | {id, codec, width, height}], audio: .capabilities.audio} end' <<< "$j")"
done
say "the disabled camera: $(jq -c .error <<< "$shed")"
check "both added with the synology driver" test "$(jq -r .brand <<< "$drive")$(jq -r .brand <<< "$garden")" = synologysynology
check "the disabled camera is refused" test "$(jq -r .error.code <<< "$shed")" = unsupported
check "the Garden's stream is H.265" test "$(jq -r '.streams[0].codec' <<< "$garden")" = h265
check "the Driveway came online" wait_for 30 online "$c1"
check "the Garden came online" wait_for 30 online "$c2"
soak_check "the Driveway (H.264, AAC)" "$c1"
# Headless Chrome has no H.265 over WebRTC here: the hub's own viewer.
probe_check "the Garden (H.265, G.711 A-law)" "$c2" h265
s=$(state)
say "the fake: $(jq -c '{logins, livePaths, rtspOk, rtspRefused, snapshots, recordingLists}' <<< "$s")"
check "a live view path for each connect, every RTSP login a key it handed out" test "$(jq '.livePaths >= 2 and .rtspOk >= 2 and .rtspRefused == 0' <<< "$s")" = true
check "the streams were read at the address typed, not the NAS's other one" sh -c "! sed 's/\x1b\[[0-9;]*m//g' '$PRIV/hub.log' | grep -q 192.0.2.10"
curl -sS -X POST "$FAKE_URL/_fake/motion/1/on" > /dev/null
check "a motion recording on the Driveway became a hub event" wait_for 15 has_kind "$c1" motion
curl -sS -X POST "$FAKE_URL/_fake/motion/1/off" > /dev/null
check "the Driveway's motion didn't reach the Garden" sh -c "! curl -ksS '$API/v1/events?cameraId=$c2' -H 'Authorization: Bearer $owner' | jq -r '.events[].kind' | grep -qx motion"
http=$(curl -ksS -o "$PRIV/snapshot.jpg" -w '%{http_code}' "$API/v1/cameras/$c1/snapshot?stream=main" -H "Authorization: Bearer $owner")
check "a snapshot through GetSnapshot (HTTP $http)" sh -c "[ $http = 200 ] && curl -sS '$FAKE_URL/_fake/state' | jq -e '.snapshots >= 1' > /dev/null"
before=$(state | jq .logins)
curl -sS -X POST "$FAKE_URL/_fake/expire" > /dev/null
curl -sS -X POST "$FAKE_URL/_fake/motion/4/on" > /dev/null
check "after the NAS ended its sessions, a motion on the Garden still became an event" wait_for 20 has_kind "$c2" motion
check "logged in again ($(state | jq .logins) logins), no new wrong try" test "$(state | jq ".logins > $before and .refused == 1")" = true
keys=$(grep -o '5715[0-9a-f]*' "$PRIV/fake.log" | sort -u | head -3)
no_leaks "Synology" "$PASS" not-the-password 5715000000
say ""
say "Synology QA: $fails failed"
exit $((fails > 0))
