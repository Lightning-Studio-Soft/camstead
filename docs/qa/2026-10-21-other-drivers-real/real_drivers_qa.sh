#!/usr/bin/env bash
# The drivers other brands use, on a real camera: the test E1 Pro speaks
# ONVIF (Profile S/T) and plain RTSP too, so it stands in for any ONVIF or
# RTSP camera. A fresh hub (--no-cloud, no time zone set: it writes nothing
# to the camera), the test login from ~/.config/camstead/cam.env
# (CAM_USER/CAM_PASS, never printed), then:
#   1. brand "onvif" (ADR 0051): streams, capabilities, a snapshot, the
#      preset list (read only), 20 s of live view on sub and on main in
#      headless Chrome (frames and sound), then removed;
#   2. brand "rtsp" with the camera's own links (ADR 0052's pasted link):
#      20 s of live view on sub and main, then removed.
# No PTZ move, no sound played, no setting written. Pictures stay in
# private/; qa.txt has no password and no serial.
# From the repo root, under the camera lock:
#   nix develop .#rust -c app/tool/lock.sh camera docs/qa/2026-10-21-other-drivers-real/real_drivers_qa.sh <out> <camera>
set -uo pipefail
OUT=${1:?the output folder}
HOST=${2:?pass the camera address}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
PRIV=$ROOT/docs/qa/2026-10-21-other-drivers-real/private/run
PORT=19543 UDP=19553 DEV=19583
. ~/.config/camstead/cam.env
mkdir -p "$OUT" "$PRIV"
rm -rf "$PRIV/hub"
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
fails=0
check() { if [ "$1" = 0 ]; then say "ok: $2"; else say "FAILED: $2"; fails=$((fails + 1)); fi; }

add() { # json body (built with jq, the password never on a command line)
  curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-
}
soak() { # stream seconds: headless Chrome on the hub's console; prints the last second's report
  local stream=$1 secs=$2 chrome
  google-chrome-stable --headless=new --disable-gpu --no-first-run --user-data-dir="$PRIV/chrome-$cam-$stream" \
    --autoplay-policy=no-user-gesture-required \
    "http://127.0.0.1:$DEV/?soak=$stream&seconds=$secs&audio=1&camera=$cam" > "$PRIV/chrome-$cam-$stream.log" 2>&1 &
  chrome=$!
  pids+=($chrome)
  sleep $((secs + 10))
  kill "$chrome" 2> /dev/null
  sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | sed -n 's/.*dev report report=//p' | grep '"soak"' | grep -v '"done"' |
    jq -c --arg s "$stream" --arg c "$cam" 'select(.soak == $s and .camera == $c)' | tail -1
}
live() { # label: sub and main, each must play with sound
  local label=$1 stream last
  for stream in sub main; do
    last=$(soak "$stream" "${SOAK_SECS:-20}")
    say "$label $stream, the last second: $(jq -c '{second, frames, size, state, audio: (.audio | {packets, samples, concealed})}' <<< "$last")"
    [ "$(jq '.frames > 50 and .state == "connected" and .audio.packets > 500' <<< "$last")" = true ]
    check $? "$label: live view on $stream plays, with sound"
  done
}

start_hub
say "the hub: $(cd "$ROOT" && git log -1 --format='%h')"

say ""
say "### 1. the ONVIF driver"
start=$(ms)
reply=$(jq -cn --arg h "$HOST" --arg u "${CAM_USER:-admin}" --arg p "$CAM_PASS" '{brand:"onvif",host:$h,username:$u,password:$p,name:"QA ONVIF"}' | add)
cam=$(jq -r .id <<< "$reply")
if [ -z "$cam" ] || [ "$cam" = null ]; then
  # The E1 Pro ships (and resets) with ONVIF off: turning it on is a change
  # to the test camera (AGENTS.md), so this part waits for their OK.
  say "skipped: no ONVIF at this address ($(jq -c .error <<< "$reply" 2> /dev/null)); the camera's GetNetPort says onvifEnable 0"
else
wait_online
c=$(hub GET "/v1/cameras/$cam")
say "added as $(jq -r .brand <<< "$c") in $(( $(ms) - start )) ms: model $(jq -r .model <<< "$c")"
say "streams: $(jq -c '[.streams[] | {id, codec, width, height, fps}]' <<< "$c")"
say "capabilities: $(jq -c '.capabilities | {snapshot, audio, talk, ptz: (.ptz // null), codecSwitch, detections, privacy}' <<< "$c")"
[ "$(jq -r .brand <<< "$c")" = onvif ]
check $? "ONVIF: added through the ONVIF driver"
code=$(curl -ksS -o "$PRIV/onvif_snapshot.jpg" -w '%{http_code}' "$API/v1/cameras/$cam/snapshot" -H "Authorization: Bearer $owner")
size=$(stat -c %s "$PRIV/onvif_snapshot.jpg" 2> /dev/null || echo 0)
say "snapshot: HTTP $code, $size bytes, $(file -b "$PRIV/onvif_snapshot.jpg" | cut -c1-40)"
[ "$code" = 200 ] && [ "$size" -gt 10000 ]
check $? "ONVIF: a snapshot"
presets=$(hub GET "/v1/cameras/$cam/ptz/presets")
say "presets (read only): $(jq -c '{count: ((.presets // []) | length), error: .error.code}' <<< "$presets" 2> /dev/null)"
live ONVIF
sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -i 'onvif' | grep -i 'pull\|subscri\|event' | sed 's/^.*Z //' | sort -u | head -5 | tee -a "$OUT/qa.txt"
hub DELETE "/v1/cameras/$cam" > /dev/null
fi

say ""
say "### 2. the RTSP driver, the camera's own links"
start=$(ms)
reply=$(jq -cn --arg h "$HOST" --arg u "${CAM_USER:-admin}" --arg p "$CAM_PASS" \
  '{brand:"rtsp",host:$h,username:$u,password:$p,name:"QA RTSP",mainUrl:("rtsp://" + $h + ":554/h264Preview_01_main"),subUrl:("rtsp://" + $h + ":554/h264Preview_01_sub")}' | add)
cam=$(jq -r .id <<< "$reply")
[ -n "$cam" ] && [ "$cam" != null ] || fail "the camera wasn't added through RTSP: $(jq -c .error <<< "$reply" 2> /dev/null || echo "$reply" | head -c 300)"
wait_online
c=$(hub GET "/v1/cameras/$cam")
say "added as $(jq -r .brand <<< "$c") in $(( $(ms) - start )) ms; streams: $(jq -c '[.streams[] | {id, codec, width, height}]' <<< "$c"); audio $(jq .capabilities.audio <<< "$c")"
[ "$(jq -r .brand <<< "$c")" = rtsp ]
check $? "RTSP: added through the RTSP driver"
live RTSP
hub DELETE "/v1/cameras/$cam" > /dev/null
[ "$(grep -c -F -- "$CAM_PASS" "$PRIV/hub.log")" = 0 ]
check $? "the password is in no hub log line"

say ""
say "failures: $fails"
exit "$fails"
