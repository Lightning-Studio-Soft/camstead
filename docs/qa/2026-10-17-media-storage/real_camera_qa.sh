#!/usr/bin/env bash
# The camera's card, sounds and picture through a fresh hub on the owner's
# camera (2026-10-17, README here), from the repo root in `nix develop
# .#rust`, holding the shared camera lock for the whole run:
#   app/tool/lock.sh camera docs/qa/2026-10-17-media-storage/real_camera_qa.sh <out dir> <camera host>
# CAM_USER (default admin) and CAM_PASS: the camera's login (admin with
# CAM_PASS unset or empty: a reset camera's
# factory login).
#
# A fresh hub (--no-cloud) adds the camera as a Reolink, reads its card,
# sounds and display section through the API, records 24/7 on sub, and
# headless Chrome watches sub through the hub's console (`?soak=sub`).
# Meanwhile, through the API, each put back as it was:
#   - at 30 s the sub stream's frame rate 10 → 7, at 90 s back to 10 (the
#     hub reconnects, reads the camera's streams again, measures its bit
#     rate again; the recording and the viewer go on);
#   - at 120 s the speaker's volume −5 and back (silent);
#   - at 130 s the brightness +8 and back.
# Then every segment is ffprobed (size, frames per second) and the viewer's
# frames are counted. **Never** a format, a sound, an admin or a network
# change. The segments are frames of a real home: they stay in private/
# (gitignored) only while ffprobe reads them, and the hub's data is deleted
# at the end. Ports: hub 19044 (UDP 19054, console 19084).
set -uo pipefail
OUT=${1:?out dir}
HOST=${2:?camera host}
PASS=${CAM_PASS-}
CAM_USER=${CAM_USER:-admin}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-17-media-storage/private/real
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=19044 UDP=19054 DEV=19084
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() {
  [ -n "${cam:-}" ] && hub DELETE "/v1/cameras/$cam" > /dev/null 2>&1
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
  sleep 1
  rm -rf "$PRIV/hub" "$PRIV/chrome"
}
trap cleanup EXIT
: > "$OUT/qa.txt"

start_hub
body=$(jq -cn --arg h "$HOST" --arg p "$PASS" --arg u "$CAM_USER" '{brand:"reolink",host:$h,username:$u,password:$p,name:"QA camera"}')
r=$(hub POST /v1/cameras "$body")
cam=$(printf '%s' "$r" | jq -r .id)
[ -n "$cam" ] && [ "$cam" != null ] || fail "no camera: $(printf '%s' "$r" | jq -c .error)"
wait_online
info=$(hub GET "/v1/cameras/$cam")
say "camera: $(printf '%s' "$info" | jq -r '"\(.model) \(.firmware)"'); capabilities card $(printf '%s' "$info" | jq .capabilities.card), sounds $(printf '%s' "$info" | jq .capabilities.sounds)"
streams() { hub GET "/v1/cameras/$cam" | jq -c '[.streams[] | "\(.id) \(.width)x\(.height) \(.fps) fps \(.bitrateKbps) kbps"]'; }
say "streams: $(streams)"
say "the hub: $(cd "$ROOT" && git log -1 --format='%h') + this change"

# ---- read: the card, sounds, the display section --------------------------------
card=$(hub GET "/v1/cameras/$cam/card")
printf '%s\n' "$card" > "$OUT/card.json"
say "card: $(printf '%s' "$card" | jq -c .)"
sounds=$(hub GET "/v1/cameras/$cam/sounds")
printf '%s\n' "$sounds" > "$OUT/sounds.json"
say "sounds: $(printf '%s' "$sounds" | jq -c .)"
display=$(hub GET "/v1/cameras/$cam/settings/display")
printf '%s\n' "$display" > "$PRIV/display.json"
say "display: $(printf '%s' "$display" | jq -r '[.fields[] | "\(.id)=\(.value)\(if .writable then "" else " (info)" end)"] | join(", ")')"
value() { # a display field's value, asked again while the camera's HTTPS is busy
  local v
  for _ in $(seq 1 10); do
    v=$(hub GET "/v1/cameras/$cam/settings/display" | jq -r --arg id "$1" '.fields[]? | select(.id == $id) | .value')
    [ -n "$v" ] && { echo "$v"; return; }
    sleep 3
  done
  fail "the camera's display settings didn't answer"
}
patch() { # field value expected → the answer's value of that field, or its error
  hub PATCH "/v1/cameras/$cam/settings/display" "$(jq -cn --arg f "$1" --argjson v "$2" --argjson e "$3" '{field:$f,value:$v,expected:$e}')" |
    jq -c --arg f "$1" 'if .error then .error else (.fields[] | select(.id == $f) | .value) end'
}

# ---- 24/7, a viewer, the changes ---------------------------------------------------
say ""
say "24/7 on sub: $(plan continuous sub 1 | jq -c .plan)"
# The camera's RTSP can take a while to answer after it's added (its
# service switched on): the run starts once the hub records.
w0=$(ms)
for _ in $(seq 1 180); do
  [ "$(hub GET "/v1/cameras/$cam/local-recording" | jq .status.capturing)" = true ] && break
  sleep 0.5
done
say "recording after $(( $(ms) - w0 )) ms"
a0=$(ms)
google-chrome-stable --headless=new --disable-gpu --no-first-run --user-data-dir="$PRIV/chrome" \
  --autoplay-policy=no-user-gesture-required "http://127.0.0.1:$DEV/?soak=sub&seconds=170" > "$PRIV/chrome.log" 2>&1 &
pids+=($!)
say "a viewer: headless Chrome on the console, ?soak=sub&seconds=170"
at() { while [ $(( $(ms) - a0 )) -lt $(( $1 * 1000 )) ]; do sleep 0.5; done; }
wait_fps() { # fps: how long until the hub shows sub at it
  local t0; t0=$(ms)
  for _ in $(seq 1 60); do
    [ "$(hub GET "/v1/cameras/$cam" | jq '.streams[] | select(.id == "sub") | .fps')" = "$1" ] && { echo $(( $(ms) - t0 )); return; }
    sleep 0.5
  done
  echo never
}
fps0=$(value sdFps)
at 30
c1=$(ms)
say "  30s: sdFps $fps0 → 7: $(patch sdFps 7 "$fps0") in $(( $(ms) - c1 )) ms; the hub showed 7 fps after $(wait_fps 7) ms; streams $(streams)"
at 90
c2=$(ms)
say "  90s: sdFps 7 → $fps0: $(patch sdFps "$fps0" 7) in $(( $(ms) - c2 )) ms; the hub showed $fps0 fps after $(wait_fps "$fps0") ms"
at 120
for _ in $(seq 1 10); do
  s=$(hub GET "/v1/cameras/$cam/sounds")
  printf '%s' "$s" | jq -e .revision > /dev/null 2>&1 && break
  sleep 3
done
v=$(printf '%s' "$s" | jq '.volumes[] | select(.kind == "speaker") | .value')
r1=$(hub PUT "/v1/cameras/$cam/sounds" "$(jq -cn --arg r "$(printf '%s' "$s" | jq -r .revision)" --argjson v $((v - 5)) '{revision:$r,volumes:{speaker:$v}}')")
r2=$(hub PUT "/v1/cameras/$cam/sounds" "$(jq -cn --arg r "$(printf '%s' "$r1" | jq -r .revision)" --argjson v "$v" '{revision:$r,volumes:{speaker:$v}}')")
say "  120s: speaker $v → $(printf '%s' "$r1" | jq '.volumes[] | select(.kind == "speaker") | .value') → $(printf '%s' "$r2" | jq '.volumes[] | select(.kind == "speaker") | .value') (read back each time)"
at 130
b=$(value brightness)
say "  130s: brightness $b → $(patch brightness $((b + 8)) "$b") → $(patch brightness "$b" $((b + 8)))"
at 175
plan off sub 1 > /dev/null
sleep 3
a1=$(ms)
hub_log
say "streams at the end: $(streams)"
sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -E "encoder changed|encoder after a change|measuring its bit rate|stream ended|streaming source|picture changed|continuous recording: gap" |
  sed -E 's/[0-9]{1,3}(\.[0-9]{1,3}){3}/<camera>/g' | tee -a "$OUT/qa.txt"

# ---- segments: size and frame rate --------------------------------------------------
say ""
say "### 24/7 segments (start, ms, size, frames, fps)"
segments "$a0" "$a1"
n=0
while IFS=$'\t' read -r id start dur _size rec; do
  [ "$rec" = true ] && continue
  curl -ksS "$API/v1/clips/$id" -H "Authorization: Bearer $owner" -o "$PRIV/seg.mp4"
  s=$(ffprobe -v error -select_streams v:0 -show_entries stream=width,height -of csv=s=x:p=0 "$PRIV/seg.mp4")
  f=$(ffprobe -v error -count_frames -select_streams v:0 -show_entries stream=nb_read_frames -of csv=p=0 "$PRIV/seg.mp4")
  rm -f "$PRIV/seg.mp4"
  n=$((n + 1))
  say "$(iso "$start") | $dur | $s | $f | $(awk -v f="$f" -v d="$dur" 'BEGIN { if (d > 0) printf "%.1f", f * 1000 / d }')"
done < "$PRIV/segments.tsv"
say "$n segments"
gaps_of "$(date -u +%F)" | tee -a "$OUT/qa.txt"

# ---- the viewer ---------------------------------------------------------------------
say ""
sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | sed -n 's/.*dev report report=//p' | grep '"soak"' | grep -v '"done"' > "$PRIV/soak.jsonl"
jq -r '"\(.second) \(.frames) \(.size) \(.state)"' "$PRIV/soak.jsonl" > "$OUT/soak.txt"
longest=$(awk '{ if (NR > 1 && $2 == prev) run++; else run = 0; if (run > max) max = run; prev = $2 } END { print max + 0 }' "$OUT/soak.txt")
say "viewer: $(wc -l < "$OUT/soak.txt") seconds, $(tail -1 "$OUT/soak.txt" | cut -d' ' -f2) frames, longest stretch without a new frame ${longest} s, last state $(tail -1 "$OUT/soak.txt" | cut -d' ' -f4)"
say "display now: sdFps $(value sdFps), brightness $(value brightness); speaker $(hub GET "/v1/cameras/$cam/sounds" | jq '.volumes[] | select(.kind == "speaker") | .value')"
exit 0
