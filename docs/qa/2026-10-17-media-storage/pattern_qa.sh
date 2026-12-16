#!/usr/bin/env bash
# A camera's new resolution, followed by a fresh hub (2026-10-17, README
# here), from the repo root in `nix develop .#rust`:
#   docs/qa/2026-10-17-media-storage/pattern_qa.sh <out dir>
#
# The camera is mediamtx + two ffmpeg test patterns (main 1280x720 at 20
# fps, sub 896x512 at 10 fps with a keyframe every second), added as an
# `rtsp` camera. While the hub records 24/7 on sub, a time lapse takes a
# sub keyframe every second, a manual recording runs, a simulated person
# spans the change and headless Chrome watches sub through the hub's
# console (`?soak=sub`), the sub ffmpeg is stopped at about 30 s and started
# again at 640x360: what a camera does when its encoder restarts with a new
# resolution. A second person comes after it.
#
# Checked: every segment, event clip, manual recording and time-lapse clip
# is ffprobed (one size each: 896x512 before the change, 640x360 after);
# the manual recording stopped by itself (`stream_changed`); the time lapse
# went on in a new clip; the viewer's frames kept coming and its picture
# became 640x360. Ports: hub 18944 (UDP 18955, console 18984), RTSP 18956.
set -uo pipefail
OUT=${1:?out dir}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-17-media-storage/private/pattern
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=18944 UDP=18955 DEV=18984 RTSP=18956
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"

printf 'logLevel: warn\nrtspAddress: :%s\nrtpAddress: :18958\nrtcpAddress: :18959\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\npaths:\n  all_others:\n' "$RTSP" > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
publish() { # path size fps kbps gop: the pid in $last_pid
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=$2:rate=$3" -vf "noise=alls=12:allf=t" -c:v libx264 \
    -preset ultrafast -tune zerolatency -b:v "$4k" -maxrate "$4k" -bufsize "$((2 * $4))k" -g "$5" -keyint_min "$5" \
    -sc_threshold 0 -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$RTSP/$1" >> "$PRIV/ffmpeg-$1.log" 2>&1 &
  last_pid=$!
  pids+=("$last_pid")
}
publish main 1280x720 20 2000 40
publish sub 896x512 10 500 10
sub_pid=$last_pid
sleep 2

start_hub
cam=$(hub POST /v1/cameras "{\"brand\":\"rtsp\",\"host\":\"\",\"username\":\"qa\",\"password\":\"test-pattern\",\"name\":\"Porch\",\"mainUrl\":\"rtsp://127.0.0.1:$RTSP/main\",\"subUrl\":\"rtsp://127.0.0.1:$RTSP/sub\"}" | jq -r .id)
[ -n "$cam" ] && [ "$cam" != null ] || fail "no camera"
wait_online
say "camera $cam: sub 896x512 10 fps, a keyframe every second"
say "the hub: $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80) (and the working tree)"

a0=$(ms)
say "24/7 on sub: $(plan continuous sub 1 | jq -c .plan)"
hub PUT "/v1/cameras/$cam/timelapse" '{"intervalSeconds":1,"spanMinutes":10,"fps":10,"stream":"sub","daily":null}' > /dev/null
lapse=$(hub POST "/v1/cameras/$cam/timelapse/start" | jq -r .running.clipId)
say "a time lapse on sub, a frame a second: clip $lapse"
manual=$(hub POST "/v1/cameras/$cam/recording" '{"stream":"sub"}' | jq -r .clip.id)
say "a manual recording on sub: clip $manual"
google-chrome-stable --headless=new --disable-gpu --no-first-run --user-data-dir="$PRIV/chrome" \
  --autoplay-policy=no-user-gesture-required "http://127.0.0.1:$DEV/?soak=sub&seconds=80" > "$PRIV/chrome.log" 2>&1 &
pids+=($!)
say "a viewer: headless Chrome on the console, ?soak=sub&seconds=80"

sleep 20
curl -sS -X POST "http://127.0.0.1:$DEV/dev/cameras/$cam/simulate/person?seconds=20" > /dev/null
say "  $(( ($(ms) - a0) / 1000 ))s: a person (simulated, 20 s: it spans the change)"
sleep 10
c0=$(ms)
kill "$sub_pid"
sleep 2
publish sub 640x360 10 400 10
sub_pid=$last_pid
say "  $(( (c0 - a0) / 1000 ))s: the sub stream stopped at $(iso "$c0") and came back at 640x360 2 s later"
sleep 25
curl -sS -X POST "http://127.0.0.1:$DEV/dev/cameras/$cam/simulate/person?seconds=5" > /dev/null
say "  $(( ($(ms) - a0) / 1000 ))s: a second person (5 s)"
sleep 30
running=$(hub GET "/v1/cameras/$cam/recording" | jq -c '{clip: .clip.id}')
say "  the manual recording now: $running"
hub POST "/v1/cameras/$cam/timelapse/stop" > /dev/null
plan off sub 1 > /dev/null
sleep 3
a1=$(ms)
hub_log

size_of() { ffprobe -v error -select_streams v:0 -show_entries stream=width,height -of csv=s=x:p=0 "$1"; }
frames_of() { ffprobe -v error -count_frames -select_streams v:0 -show_entries stream=nb_read_frames -of csv=p=0 "$1"; }
fetch() { curl -ksS "$API/v1/clips/$1" -H "Authorization: Bearer $owner" -o "$PRIV/clip.mp4"; }

# ---- 24/7 segments: one size each, the right one on each side -------------------
say ""
say "### 24/7 segments (start, ms, size, frames decoded)"
segments "$a0" "$a1"
bad=0 before=0 after=0
while IFS=$'\t' read -r id start dur _size rec; do
  [ "$rec" = true ] && continue
  fetch "$id"
  s=$(size_of "$PRIV/clip.mp4"); f=$(frames_of "$PRIV/clip.mp4")
  side=before; [ "$start" -ge "$c0" ] && side=after
  want=896x512; [ "$side" = after ] && want=640x360
  [ "$s" = "$want" ] || bad=$((bad + 1))
  [ "$side" = before ] && before=$((before + 1)) || after=$((after + 1))
  say "$(iso "$start") | $dur | $s | $f | $side"
done < "$PRIV/segments.tsv"
say "24/7: $before segment(s) before the change, $after after; wrong sizes: $bad"
gaps_of "$(date -u +%F)" | tee -a "$OUT/qa.txt"

# ---- clips: events, the manual recording, the time lapse --------------------------
say ""
say "### clips (kind, start, ms, size, frames decoded)"
clips=$(hub GET "/v1/clips?cameraId=$cam&limit=50")
printf '%s' "$clips" > "$OUT/clips.json"
cbad=0
while IFS=$'\t' read -r id kind start dur; do
  fetch "$id"
  s=$(size_of "$PRIV/clip.mp4"); f=$(frames_of "$PRIV/clip.mp4")
  t=$(iso_ms "$start")
  want=896x512; [ "$t" -ge "$c0" ] && want=640x360
  [ "$s" = "$want" ] || cbad=$((cbad + 1))
  say "$kind | $start | $dur | $s | $f"
done < <(printf '%s' "$clips" | jq -r '.clips[] | select(.segment == null) |
  [.id, (if .timelapse then "timelapse" elif .manual then "manual" else (.kinds | join(",")) end), .startedAt, .durationMs] | @tsv')
lapses=$(printf '%s' "$clips" | jq '[.clips[] | select(.timelapse)] | length')
events=$(printf '%s' "$clips" | jq '[.clips[] | select(.segment == null and (.timelapse | not) and (.manual | not))] | length')
say "clips: $events event clip(s), $lapses time-lapse clip(s); wrong sizes: $cbad"
stopped=$(sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -m1 'manual recording stopped by itself' || true)
say "manual recording: ${stopped:-no stop by itself logged}"
sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -E "picture changed|going on in a new clip" | tee -a "$OUT/qa.txt"

# ---- the viewer --------------------------------------------------------------------
say ""
say "### the viewer (second, frames decoded, size, connection)"
sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | sed -n 's/.*dev report report=//p' | grep '"soak"' | grep -v '"done"' > "$PRIV/soak.jsonl"
jq -r '"\(.second) \(.frames) \(.size) \(.state)"' "$PRIV/soak.jsonl" > "$OUT/soak.txt"
cat "$OUT/soak.txt" >> "$OUT/qa.txt"
first_new=$(jq -r 'select(.size == "640x360") | .second' "$PRIV/soak.jsonl" | head -1)
longest=$(awk '{ if (NR > 1 && $2 == prev) run++; else run = 0; if (run > max) max = run; prev = $2 } END { print max + 0 }' "$OUT/soak.txt")
last_frames=$(jq -s 'last.frames' "$PRIV/soak.jsonl")
say "viewer: 640x360 from second ${first_new:-never}; longest stretch without a new frame ${longest} s; ${last_frames} frames in all"

say ""
fails=0
[ "$bad" -eq 0 ] && [ "$after" -ge 1 ] || { say "FAILED: 24/7 segments"; fails=1; }
[ "$cbad" -eq 0 ] && [ "$lapses" -ge 2 ] && [ "$events" -ge 2 ] || { say "FAILED: clips"; fails=1; }
grep -q stream_changed <<< "${stopped:-}" || grep -qi streamchanged <<< "${stopped:-}" || { say "FAILED: the manual recording didn't say why"; fails=1; }
[ -n "$first_new" ] || { say "FAILED: the viewer never saw the new picture"; fails=1; }
[ "$fails" -eq 0 ] && say "PASSED"
exit "$fails"
