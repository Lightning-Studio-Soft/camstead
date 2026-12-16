#!/usr/bin/env bash
# The test Reolink E1 Pro: its AAC sound reaches live view as Opus after
# ADR 0050 (the Opus encoder now runs at the camera's own rate, 16 kHz,
# instead of a resample to 48 kHz). A fresh hub (--no-cloud, no time zone
# set, so it writes nothing to the camera), the camera added with the
# test login from ~/.config/camstead/cam.env (CAM_USER/CAM_PASS, never
# printed), then 30 s of headless Chrome on the sub stream and 30 s on the
# main one (the E1 Pro serves one at a time): Opus packets, samples played,
# concealed samples. Only levels are kept: no sound is stored.
# From the repo root, under the camera lock:
#   nix develop .#rust -c app/tool/lock.sh camera docs/qa/2026-10-19-reolink-sound/real_sound_qa.sh <out> [host]
set -uo pipefail
OUT=${1:?the output folder}
HOST=${2:?pass the camera address}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
PRIV=$ROOT/docs/qa/2026-10-19-reolink-sound/private/run
PORT=19443 UDP=19453 DEV=19483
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

start_hub
body=$(jq -cn --arg h "$HOST" --arg u "${CAM_USER:-admin}" --arg p "$CAM_PASS" '{brand:"reolink",host:$h,username:$u,password:$p,name:"QA camera"}')
cam=$(printf '%s' "$body" | curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @- | jq -r .id)
[ -n "$cam" ] && [ "$cam" != null ] || fail "the camera wasn't added"
wait_online
for _ in $(seq 1 30); do [ "$(hub GET "/v1/cameras/$cam" | jq .capabilities.audio)" = true ] && break; sleep 0.5; done
c=$(hub GET "/v1/cameras/$cam")
say "the hub: $(cd "$ROOT" && git log -1 --format='%h'); the camera: $(jq -r '.model + " " + (.firmware // "")' <<< "$c"), capabilities.audio $(jq .capabilities.audio <<< "$c")"
say "streams: $(jq -c '[.streams[] | {id, codec, width, height, fps}]' <<< "$c")"
[ "$(jq .capabilities.audio <<< "$c")" = true ]
check $? "the camera has sound"

say ""
say "### live view (each second: frames, Opus packets, samples played, concealed)"
for stream in sub main; do
  google-chrome-stable --headless=new --disable-gpu --no-first-run --user-data-dir="$PRIV/chrome-$stream" \
    --autoplay-policy=no-user-gesture-required \
    "http://127.0.0.1:$DEV/?soak=$stream&seconds=30&audio=1&camera=$cam" > "$PRIV/chrome-$stream.log" 2>&1 &
  chrome=$!
  pids+=($chrome)
  sleep 40
  kill "$chrome" 2> /dev/null
  sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | sed -n 's/.*dev report report=//p' | grep '"soak"' | grep -v '"done"' |
    jq -c --arg s "$stream" 'select(.soak == $s)' > "$PRIV/soak-$stream.jsonl" 2> /dev/null
  jq -r '"\(.second) \(.frames) \(.audio.packets) \(.audio.samples) \(.audio.concealed)"' "$PRIV/soak-$stream.jsonl" > "$OUT/soak_$stream.txt"
  last=$(tail -1 "$PRIV/soak-$stream.jsonl")
  say "$stream, the last second: $(jq -c '{second, frames, size, state, audio: (.audio | {packets, samples, concealed, rate})}' <<< "$last")"
  [ "$(jq '.audio.packets > 1000 and .audio.samples > 0 and .frames > 100 and (.audio.concealed // 0) < (.audio.samples / 20)' <<< "$last")" = true ]
  check $? "$stream: live sound arrives as Opus and plays (under 5 % concealed)"
done
sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep 'camstead_media::source: sound' | sed 's/^.*source: //' | sort -u | tee -a "$OUT/qa.txt"
hub DELETE "/v1/cameras/$cam" > /dev/null
say ""
say "failures: $fails"
exit "$fails"
