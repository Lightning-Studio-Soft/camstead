#!/usr/bin/env bash
# DoorBird door stations (ADR 0080), end to end on this machine, from the
# repo root:
#   nix develop .#rust -c docs/qa/2026-10-23-bridges/doorbird_qa.sh <out>
#
# No DoorBird: camstead-doorbird's fake (`fake_doorbird`: the LAN API
# behind a DoorBird user, info.cgi, image.cgi, monitor.cgi's presses and
# motion, a µ-law tone from audio-receive.cgi, audio-transmit.cgi measured,
# a lock after five wrong logins, every other call listed) and mediamtx as
# its RTSP on the paths a D10x serves (/mpeg/720p/media.amp and
# /mpeg/media.amp, H.264 without sound, Basic login with the same user);
# the hub runs with CAMSTEAD_DOORBIRD_PORTS (a DoorBird's ports are fixed).
# A fresh hub: a wrong password twice (one reaches the door station), the
# door station added with its best path, online, a 20 s soak with the
# API's sound in headless Chrome, a press as a visitor event (a ring),
# motion, a snapshot, 8 s of a 600 Hz tone spoken through the hub's talk
# path (the hub's headless viewer) and heard by the fake, a second between
# the API's connections, never a call to the door's relays, nothing secret
# in the log or database.
#
# Ports: the fake 19810, mediamtx 19811 (RTP 19812, RTCP 19813), hub 19815
# (UDP 19816, console 19817); 19819 has nothing (the HTTPS try).
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
QA=$ROOT/docs/qa/2026-10-23-bridges
PRIV=$QA/private/doorbird
rm -rf "$PRIV"
mkdir -p "$PRIV/mediamtx" "$OUT"
OUT=$(cd "$OUT" && pwd)
FAKE=19810 RTSP=19811 PORT=19815 UDP=19816 DEV=19817
export CARGO_INCREMENTAL=0 CAMSTEAD_BRAND_SCAN=off CAMSTEAD_DOORBIRD_PORTS="http=$FAKE,https=19819,rtsp=$RTSP"
# shellcheck source=lib.sh
. "$QA/lib.sh"
say "DoorBird QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80) (and the working tree)"
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --bin camstead-hub --example live_probe &&
  cargo build -q -p camstead-doorbird --features fake --example fake_doorbird) || exit 1

USER_ID=abcdef0001
PASS="qa-doorbird-$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n')"
"$ROOT/hub/target/debug/examples/fake_doorbird" --port "$FAKE" --password "$PASS" > "$PRIV/fake.log" 2>&1 &
pids+=($!)
FAKE_URL=http://127.0.0.1:$FAKE
for _ in $(seq 1 40); do curl -s -o /dev/null "$FAKE_URL/_fake/state" && break; sleep 0.25; done
state() { curl -sS "$FAKE_URL/_fake/state"; }

{
  printf 'logLevel: warn\nrtspAddress: :%s\nrtpAddress: :19812\nrtcpAddress: :19813\n' "$RTSP"
  printf 'rtspAuthMethods: [basic]\nauthMethod: internal\nauthInternalUsers:\n'
  printf '  - user: any\n    ips: ["127.0.0.1/32"]\n    permissions:\n      - action: publish\n'
  printf '  - user: %s\n    pass: %s\n    permissions:\n      - action: read\n' "$USER_ID" "$PASS"
  printf 'rtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\napi: no\nmetrics: no\npprof: no\nplayback: no\npaths:\n  all_others:\n'
} > "$PRIV/mediamtx/mediamtx.yml"
(cd "$PRIV/mediamtx" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 4
for p in "mpeg/720p/media.amp 1280x720" "mpeg/media.amp 640x480"; do
  set -- $p
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=$2:rate=10" \
    -c:v libx264 -preset ultrafast -tune zerolatency -g 10 -keyint_min 10 -sc_threshold 0 -pix_fmt yuv420p \
    -f rtsp "rtsp://127.0.0.1:$RTSP/$1" > "$PRIV/ffmpeg-${1//\//_}.log" 2>&1 &
  pids+=($!)
done
sleep 3

HUB_LOG=info,str0m=warn,camstead_doorbird=debug start_hub
login() { jq -cn --arg u "$USER_ID" --arg p "$1" '{preset:"doorbird", host:"127.0.0.1", username:$u, password:$p}'; }
for try in 1 2; do
  say "a wrong password, try $try: $(add "$(login not-the-password)" | jq -c .error)"
done
check "a wrong password reached the DoorBird once, not twice ($(state | jq .refused))" test "$(state | jq .refused)" = 1
door=$(add "$(login "$PASS")")
c1=$(jq -r .id <<< "$door")
say "added: $(jq -c 'if .error then {error} else {name, brand, model, firmware, host, streams: [.streams[] | {id, codec, width, height}], audio: .capabilities.audio, talk: .capabilities.talk, detections: .capabilities.detections} end' <<< "$door")"
check "added with the doorbird driver, its model from info.cgi" test "$(jq -r '.brand + " " + .model' <<< "$door")" = "doorbird DoorBird D1101V"
check "main is the 720p path, sub the basic one" test "$(jq -c '[.streams[] | [.width, .height]]' <<< "$door")" = '[[1280,720],[640,480]]'
check "it came online" wait_for 30 online "$c1"
soak_check "the door station (RTSP's video, the API's µ-law)" "$c1"
curl -sS -X POST "$FAKE_URL/_fake/ring" > /dev/null
check "a press became a visitor event" wait_for 15 has_kind "$c1" visitor
check "and rang" sh -c "grep -q 'doorbell ring' '$PRIV/hub.log'"
curl -sS -X POST "$FAKE_URL/_fake/motion/on" > /dev/null
check "the motion sensor became a motion event" wait_for 15 has_kind "$c1" motion
curl -sS -X POST "$FAKE_URL/_fake/motion/off" > /dev/null
http=$(curl -ksS -o "$PRIV/snapshot.jpg" -w '%{http_code}' "$API/v1/cameras/$c1/snapshot?stream=main" -H "Authorization: Bearer $owner")
check "a snapshot from image.cgi (HTTP $http)" sh -c "[ $http = 200 ] && curl -sS '$FAKE_URL/_fake/state' | jq -e '.images >= 1' > /dev/null"
probe=$(TALK_HZ=600 TALK_SECS=8 "$ROOT/hub/target/debug/examples/live_probe" "$API" "$owner" "$c1" sub 12 h264 2>&1)
printf '%s\n' "$probe" | tail -4 | sed 's/^/  probe: /' | tee -a "$OUT/qa.txt"
sleep 2
st=$(state)
say "the fake's speaker: $(jq -c '{talks, talkBytes, talkHz}' <<< "$st")"
check "the talk reached the DoorBird's speaker (over 6 s of µ-law)" test "$(jq '.talkBytes > 48000' <<< "$st")" = true
check "it heard a 600 Hz tone ($(jq .talkHz <<< "$st") Hz)" test "$(jq '(.talkHz - 600) | fabs < 40' <<< "$st")" = true
st=$(state)
say "the fake: $(jq -c '{refused, locked, infos, images, monitors, sounds, talks, minGapMs, others}' <<< "$st")"
check "a second between the API's connections (the shortest: $(jq .minGapMs <<< "$st") ms)" test "$(jq '.minGapMs >= 900' <<< "$st")" = true
check "never a call to the door's relays, a restart or anything else" test "$(jq -c .others <<< "$st")" = '[]'
no_leaks "DoorBird" "$PASS" not-the-password "$(printf '%s' "$USER_ID:$PASS" | base64)"
say ""
say "DoorBird QA: $fails failed"
exit $((fails > 0))
