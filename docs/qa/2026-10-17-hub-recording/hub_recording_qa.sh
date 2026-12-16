#!/usr/bin/env bash
# Recording to the hub (ADR 0036) on a fresh hub with a test-pattern camera
# (README here), from the repo root in `nix develop .#rust`:
#   docs/qa/2026-10-17-hub-recording/hub_recording_qa.sh <out dir> [seconds of 24/7]
#
# The camera is mediamtx + two ffmpeg test patterns with the E1 Pro's
# keyframe intervals: main 1280x720 at 20 fps with a keyframe every 2 s,
# sub 896x512 at 10 fps with one every 1 s. It is added as an `rtsp` camera.
#
# Phase A, 24/7 on sub for <seconds> (240 by default):
#   - a simulated person 40 s in (an event clip),
#   - a manual recording of 10 s at 70 s,
#   - the camera's video paused for 6 s at 110 s (SIGSTOP on its ffmpeg, as
#     the E1 Pro pauses under load),
#   - the camera gone for 15 s at 160 s (its ffmpeg killed and started
#     again: a reboot or a Wi-Fi drop; the hub's RTSP source reconnects).
# Phase B, a schedule of one minute (the next whole minute after a 70 s
# wait, in UTC: the hub's zone without Home & Away settings), to check both
# boundaries. Then every segment is fetched and ffprobed: their lengths
# against the hub's, the holes between them, the sum against wall time,
# and the day's timeline (with the event clip, the manual recording and
# the gaps). Ports: hub 18943 (UDP 18953, console 18983), RTSP 18954.
set -uo pipefail
OUT=${1:?out dir}
SECS=${2:-240}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-17-hub-recording/private/pattern
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=18943 UDP=18953 DEV=18983 RTSP=18954
# shellcheck source=lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill -CONT "$p" 2>/dev/null; kill "$p" 2>/dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"

printf 'logLevel: warn\nrtspAddress: :%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\npaths:\n  all_others:\n' "$RTSP" > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
publish() { # path size fps kbps gop: the pid in $last_pid
  ffmpeg -loglevel error -re -f lavfi -i "testsrc2=size=$2:rate=$3" -vf "noise=alls=12:allf=t" -c:v libx264 \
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
say "camera $cam: main 1280x720 20 fps keyframe 2 s, sub 896x512 10 fps keyframe 1 s"
say "the hub: $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80)"

# ---- phase A: 24/7 ------------------------------------------------------------
a0=$(ms)
r=$(plan continuous sub 1)
say "phase A: 24/7 on sub from $(iso "$a0") for ${SECS} s: $(printf '%s' "$r" | jq -c .plan)"
event_done="" manual_done="" pause_done="" drop_done="" manual_id=""
while [ $(( $(ms) - a0 )) -lt $((SECS * 1000)) ]; do
  t=$(( ($(ms) - a0) / 1000 ))
  if [ -z "$event_done" ] && [ "$t" -ge 40 ]; then
    curl -sS -X POST "http://127.0.0.1:$DEV/dev/cameras/$cam/simulate/person?seconds=5" > /dev/null
    say "  ${t}s: a person (simulated, 5 s)"; event_done=1
  fi
  if [ -z "$manual_done" ] && [ "$t" -ge 70 ]; then
    manual_id=$(hub POST "/v1/cameras/$cam/recording" '{"stream":"sub"}' | jq -r .clip.id)
    sleep 10
    hub DELETE "/v1/cameras/$cam/recording/$manual_id" > /dev/null
    say "  ${t}s: a manual recording of 10 s ($manual_id)"; manual_done=1
  fi
  if [ -z "$pause_done" ] && [ "$t" -ge 110 ]; then
    p0=$(ms); kill -STOP "$sub_pid"; sleep 6; kill -CONT "$sub_pid"
    say "  ${t}s: the camera's video paused for 6 s from $(iso "$p0")"; pause_done=1
  fi
  if [ -z "$drop_done" ] && [ "$t" -ge 160 ]; then
    d0=$(ms); kill "$sub_pid"; sleep 15
    publish sub 896x512 10 500 10
    sub_pid=$last_pid
    say "  ${t}s: the camera gone for 15 s from $(iso "$d0") (ffmpeg killed, started again)"; drop_done=1
  fi
  sleep 1
done
st=$(hub GET "/v1/cameras/$cam/local-recording")
say "  status before the switch: $(printf '%s' "$st" | jq -c .status)"

# ---- phase B: a schedule of one minute ------------------------------------------
now_s=$(date -u +%s)
w0=$(( (now_s + 70) / 60 * 60 + 60 ))
w1=$((w0 + 60))
start_hm=$(date -u -d "@$w0" +%H:%M)
end_hm=$(date -u -d "@$w1" +%H:%M)
day=$(date -u -d "@$w0" +%a | tr 'A-Z' 'a-z')
a1=$(ms)
r=$(plan schedule sub 1 "{\"kind\":\"hours\",\"rules\":[{\"days\":[\"$day\"],\"start\":\"$start_hm\",\"end\":\"$end_hm\"}]}")
say "phase B: schedule $day $start_hm–$end_hm UTC: $(printf '%s' "$r" | jq -c .plan.schedule)"
while [ "$(date -u +%s)" -lt $((w1 + 20)) ]; do sleep 2; done
b1=$(ms)
hub_log

# ---- the checks ----------------------------------------------------------------
check_segments A "$a0" "$a1"
check_segments B "$((w0 * 1000 - 30000))" "$b1"
say ""
say "phase B: the window is $(iso $((w0 * 1000))) to $(iso $((w1 * 1000)))"
if [ -s "$PRIV/segments.tsv" ]; then
  bs=$(head -1 "$PRIV/segments.tsv" | cut -f2)
  be=$(tail -1 "$PRIV/segments.tsv" | awk -F'\t' '{ print $2 + $3 }')
  say "phase B: first segment starts $((bs - w0 * 1000)) ms after the window opened; last ends $((be - w1 * 1000)) ms after it closed"
fi
say ""
for d in $(printf '%s\n%s\n' "$(date -u -d "@$((a0 / 1000))" +%F)" "$(date -u +%F)" | sort -u); do
  timeline_summary "$d"
done
t=$(cat "$OUT"/timeline_*.json | jq -s '[.[].items[]]')
clips=$(printf '%s' "$t" | jq '[.[] | select(.source == "clip" and .manual == false)] | length')
manual=$(printf '%s' "$t" | jq '[.[] | select(.source == "clip" and .manual == true)] | length')
runs=$(printf '%s' "$t" | jq '[.[] | select(.source == "continuous")] | length')
gaps=$(printf '%s' "$t" | jq '[.[] | select(.source == "gap")] | length')
say ""
say "timeline: $runs continuous runs, $clips event clip(s), $manual manual recording(s), $gaps gap(s)"
[ "$clips" -ge 1 ] && [ "$manual" -ge 1 ] && [ "$runs" -ge 2 ] || fail "the timeline misses something"
exit 0
