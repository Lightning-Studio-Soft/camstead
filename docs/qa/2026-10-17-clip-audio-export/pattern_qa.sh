#!/usr/bin/env bash
# Sound in the hub's video, longer manual recordings and exports of 24/7
# video, on a fresh hub with a test-pattern camera that has sound (README
# here), from the repo root in `nix develop .#rust`:
#   docs/qa/2026-10-17-clip-audio-export/pattern_qa.sh <out dir> [seconds of 24/7] [long: 1|0]
#
# The camera is mediamtx + two ffmpeg test patterns with the E1 Pro's
# keyframe intervals (main 1280x720 20 fps, a keyframe every 2 s; sub
# 896x512 10 fps, one every 1 s) and its sound (AAC-LC, 16 kHz mono,
# 32 kbit/s): a quiet 440 Hz bed, and every 2 s a white frame with a
# 100 ms 1 kHz beep at the same moment, so sync can be measured in what
# the hub writes. Added as an `rtsp` camera to a fresh hub (--no-cloud).
#
#   - 24/7 on sub for <seconds> (300 by default): a manual recording of 20 s
#     at 15 s, a simulated person at 40 s (an event clip), the sub ffmpeg
#     paused 6 s at 200 s (SIGSTOP) and killed and started again 15 s later
#     at 240 s;
#   - with <long> 1 (the default), a manual recording on main from 50 s that
#     nobody stops: it must stop by itself at 30 minutes, announced on the
#     WebSocket as `recordingStopped` (`time_limit`);
#   - then every segment, the clips and two exports (3 whole minutes, and
#     the whole 24/7 span with its gap) are fetched and checked: ffprobe's
#     packets per stream (start, end), the beeps against the flashes, the
#     bed's dropouts, a full decode, the minutes' contiguity.
# Ports: hub 19143 (UDP 19153, console 19183), RTSP 19154.
set -uo pipefail
OUT=${1:?out dir}
SECS=${2:-300}
LONG=${3:-1}
ROOT=$(git rev-parse --show-toplevel)
QA=$ROOT/docs/qa/2026-10-17-clip-audio-export
PRIV=$QA/private/pattern
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=19143 UDP=19153 DEV=19183 RTSP=19154
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
# shellcheck source=av.sh
. "$QA/av.sh"
cleanup() { for p in "${pids[@]}"; do kill -CONT "$p" 2>/dev/null; kill "$p" 2>/dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"

printf 'logLevel: warn\nrtspAddress: :%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\npaths:\n  all_others:\n' "$RTSP" > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
publish() { # path size fps kbps gop: the pid in $last_pid
  local graph="testsrc2=size=$2:rate=$3,drawbox=x=0:y=0:w=iw:h=ih:color=white:t=fill:enable=lt(mod(t\,2)\,0.1),noise=alls=12:allf=t[out0];aevalsrc=exprs=if(lt(mod(t\,2)\,0.1)\,0.5*sin(2*PI*1000*t)\,0.05*sin(2*PI*440*t)):s=16000:c=mono[out1]"
  ffmpeg -loglevel error -re -f lavfi -i "$graph" -c:v libx264 -preset ultrafast -tune zerolatency \
    -b:v "$4k" -maxrate "$4k" -bufsize "$((2 * $4))k" -g "$5" -keyint_min "$5" -sc_threshold 0 -pix_fmt yuv420p \
    -c:a aac -b:a 32k -ar 16000 -ac 1 -f rtsp "rtsp://127.0.0.1:$RTSP/$1" >> "$PRIV/ffmpeg-$1.log" 2>&1 &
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
for _ in $(seq 1 20); do [ "$(hub GET "/v1/cameras/$cam" | jq .capabilities.audio)" = true ] && break; sleep 0.5; done
say "camera $cam: main 1280x720 20 fps keyframe 2 s, sub 896x512 10 fps keyframe 1 s, AAC-LC 16 kHz mono"
say "capabilities.audio $(hub GET "/v1/cameras/$cam" | jq .capabilities.audio); local-recording audio $(hub GET "/v1/cameras/$cam/local-recording" | jq -c .audio)"
say "the hub: $(cd "$ROOT" && git log -1 --format='%h') + this change"
# The hub's live updates, for recordingStopped.
nix shell nixpkgs#websocat -c websocat -n -U -k "wss://127.0.0.1:$PORT/v1/ws" -H="Authorization: Bearer $owner" \
  < /dev/null > "$PRIV/ws.log" 2>&1 &
pids+=($!)

# One file's numbers: streams, sync, dropouts, decode errors.
probe() { # label file [expected ms]
  local label=$1 f=$2 v a s d e
  v=$(streams_of "$f" | awk '$1 == "video"')
  a=$(streams_of "$f" | awk '$1 == "audio"')
  s=$(sync_of "$f")
  d=$(dropouts_of "$f")
  e=$(decode_errors "$f")
  say "$label | video $(cut -d' ' -f2- <<< "$v") | audio $(cut -d' ' -f2- <<< "${a:-none - - - -}") | sync $s | dropouts $d | decode errors $e"
  printf '%s\t%s\t%s\t%s\t%s\n' "$label" "$v" "$a" "$s" "$e" >> "$PRIV/probes.tsv"
}
fetch() { curl -ksS "$API$1" -H "Authorization: Bearer $owner" -o "$2"; }

# ---- 24/7 on sub, a manual recording, an event, the long recording ----------------
a0=$(ms)
r=$(plan continuous sub 1)
say "24/7 on sub from $(iso "$a0") for ${SECS} s: $(printf '%s' "$r" | jq -c .plan)"
manual_done="" event_done="" long_done="" pause_done="" drop_done="" manual_id="" long_id="" ref_done=""
while [ $(( $(ms) - a0 )) -lt $((SECS * 1000)) ]; do
  t=$(( ($(ms) - a0) / 1000 ))
  if [ -z "$ref_done" ] && [ "$t" -ge 5 ]; then
    # The reference: ffmpeg's own RTSP client on the same stream, 60 s.
    ffmpeg -nostdin -loglevel error -rtsp_transport tcp -i "rtsp://127.0.0.1:$RTSP/sub" -t 60 -c copy "$PRIV/ref.mp4" &
    pids+=($!)
    ref_done=1
  fi
  if [ -z "$manual_done" ] && [ "$t" -ge 15 ]; then
    manual_id=$(hub POST "/v1/cameras/$cam/recording" '{"stream":"sub"}' | jq -r .clip.id)
    sleep 20
    hub DELETE "/v1/cameras/$cam/recording/$manual_id" > /dev/null
    say "  ${t}s: a manual recording of 20 s on sub ($manual_id)"; manual_done=1
  fi
  if [ -z "$event_done" ] && [ "$t" -ge 40 ]; then
    curl -sS -X POST "http://127.0.0.1:$DEV/dev/cameras/$cam/simulate/person?seconds=5" > /dev/null
    say "  ${t}s: a person (simulated, 5 s)"; event_done=1
  fi
  if [ -z "$long_done" ] && [ "$LONG" = 1 ] && [ "$t" -ge 50 ]; then
    r=$(hub POST "/v1/cameras/$cam/recording" '{"stream":"main"}')
    long_id=$(printf '%s' "$r" | jq -r .clip.id)
    l0=$(ms)
    say "  ${t}s: a manual recording on main that nobody stops ($long_id; limits $(printf '%s' "$r" | jq -c '{limitSeconds, limitBytes}'))"
    long_done=1
  fi
  if [ -z "$pause_done" ] && [ "$t" -ge 200 ]; then
    p0=$(ms); kill -STOP "$sub_pid"; sleep 6; kill -CONT "$sub_pid"
    say "  ${t}s: the camera paused for 6 s from $(iso "$p0")"; pause_done=1
  fi
  if [ -z "$drop_done" ] && [ "$t" -ge 240 ]; then
    d0=$(ms); kill "$sub_pid"; sleep 15
    publish sub 896x512 10 500 10
    sub_pid=$last_pid
    say "  ${t}s: the camera gone for 15 s from $(iso "$d0") (ffmpeg killed, started again)"; drop_done=1
  fi
  sleep 1
done
a1=$(ms)
r=$(plan events sub 1)
say "back to events at $(iso "$a1")"
sleep 3
hub_log

# ---- the minutes ---------------------------------------------------------------
segments "$a0" "$a1"
say ""
say "### segments (24/7 on sub): # | start (UTC) | durationMs | hole before ms | then per file: video codec first-pts end packets | audio … | sync flashes beeps mean-ms max-ms | dropouts n s | decode errors"
n=0 prev_end="" sum=0 holes=0 bad=0
: > "$PRIV/probes.tsv"
: > "$PRIV/minutes.tsv"
while IFS=$'\t' read -r id start dur size rec; do
  [ "$rec" = true ] && continue
  n=$((n + 1))
  hole=-
  [ -n "$prev_end" ] && hole=$(( start - prev_end )) && [ "$hole" -gt 0 ] && holes=$((holes + hole))
  prev_end=$((start + dur)); sum=$((sum + dur))
  fetch "/v1/clips/$id" "$PRIV/seg.mp4"
  printf '%s\t%s\t%s\t%s\t%s\n' "$n" "$id" "$start" "$dur" "$(audio_edges "$PRIV/seg.mp4")" >> "$PRIV/minutes.tsv"
  say "$n | $(iso "$start") | $dur | $hole"
  probe "  minute $n" "$PRIV/seg.mp4"
  rm -f "$PRIV/seg.mp4"
done < "$PRIV/segments.tsv"
say "minutes: $n; sum of durations $sum ms; holes between them $holes ms"
# A frame of sound in two minutes would play twice: the last packet of
# each minute against the first of the next (the hub's silent frame aside).
dups=$(awk -F'\t' -v s="$SILENT_MD5" '{ split($5, e, " "); if (NR > 1 && e[1] == last && e[1] != s) d++; last = e[2] } END { print d + 0 }' "$PRIV/minutes.tsv")
say "joins where a minute starts with the frame the last one ended with: $dups"
[ -s "$PRIV/ref.mp4" ] && probe "reference: ffmpeg's own RTSP client, 60 s of the same sub stream" "$PRIV/ref.mp4"

# ---- the clips -------------------------------------------------------------------
say ""
say "### clips"
fetch "/v1/clips/$manual_id" "$PRIV/manual.mp4"
say "manual recording (sub, 20 s): $(hub GET "/v1/clips/$manual_id/meta" | jq -c '{durationMs, sizeBytes, manual, kept}')"
probe "  manual" "$PRIV/manual.mp4"
event_clip=$(hub GET "/v1/clips?cameraId=$cam&limit=10" | jq -r '[.clips[] | select(.manual == false)][0].id')
fetch "/v1/clips/$event_clip" "$PRIV/event.mp4"
say "event clip (person): $(hub GET "/v1/clips/$event_clip/meta" | jq -c '{durationMs, sizeBytes, kinds}')"
probe "  event" "$PRIV/event.mp4"
rm -f "$PRIV/manual.mp4" "$PRIV/event.mp4"

# ---- exports ----------------------------------------------------------------------
export_of() { # label from-ms to-ms
  local r id st
  r=$(hub POST "/v1/cameras/$cam/exports" "{\"from\":\"$(iso "$2")\",\"to\":\"$(iso "$3")\"}")
  id=$(printf '%s' "$r" | jq -r .id)
  [ -n "$id" ] && [ "$id" != null ] || { say "$1: no export: $(printf '%s' "$r" | jq -c .error)"; return 1; }
  local t0; t0=$(ms)
  for _ in $(seq 1 600); do
    st=$(hub GET "/v1/exports/$id")
    [ "$(printf '%s' "$st" | jq -r .state)" != preparing ] && break
    sleep 0.2
  done
  say "$1: prepared in $(( $(ms) - t0 )) ms: $(printf '%s' "$st" | jq -c '{state, startedAt, durationMs, sizeBytes, segments, skippedMs, audio}')"
  # Fetched in two parts (as through the tunnel) and whole: the same bytes.
  local size half
  size=$(printf '%s' "$st" | jq .sizeBytes); half=$((size / 2))
  curl -ksS -r "0-$((half - 1))" "$API/v1/exports/$id/video" -H "Authorization: Bearer $owner" -o "$PRIV/x1"
  curl -ksS -r "$half-" "$API/v1/exports/$id/video" -H "Authorization: Bearer $owner" -o "$PRIV/x2"
  cat "$PRIV/x1" "$PRIV/x2" > "$PRIV/parts.mp4"
  fetch "/v1/exports/$id/video" "$PRIV/export.mp4"
  cmp -s "$PRIV/parts.mp4" "$PRIV/export.mp4" && say "  two Range parts = the whole file ($size bytes)" || say "  FAILED: the parts differ from the whole"
  probe "  $1" "$PRIV/export.mp4"
  printf '%s' "$st" > "$PRIV/export.json"
  hub DELETE "/v1/exports/$id" > /dev/null
  rm -f "$PRIV/x1" "$PRIV/x2" "$PRIV/parts.mp4" "$PRIV/export.mp4"
}
say ""
say "### exports"
# Three whole minutes (the first three: before the pause), edge to edge.
m1=$(sed -n 1p "$PRIV/minutes.tsv"); m3=$(sed -n 3p "$PRIV/minutes.tsv")
e_from=$(cut -f3 <<< "$m1"); e_to=$(( $(cut -f3 <<< "$m3") + $(cut -f4 <<< "$m3") ))
three=$(head -3 "$PRIV/minutes.tsv" | awk -F'\t' '{ s += $4 } END { print s }')
export_of "export of minutes 1-3" "$e_from" "$e_to"
say "  the three minutes' durations add up to $three ms; the export's durationMs is $(jq .durationMs "$PRIV/export.json")"
[ "$(jq .durationMs "$PRIV/export.json")" = "$three" ] || say "  FAILED: the export isn't the sum of its minutes"
# The whole span, with the pause and the drop.
export_of "export of the whole 24/7 span" "$a0" "$a1"

# ---- the long recording ---------------------------------------------------------------
if [ "$LONG" = 1 ]; then
  say ""
  say "### the long recording (main, nobody stops it)"
  until [ "$(hub GET "/v1/cameras/$cam/recording" | jq -r '.clip.id // empty')" != "$long_id" ]; do
    [ $(( $(ms) - l0 )) -lt $((31 * 60000)) ] || { say "FAILED: still recording after 31 minutes"; break; }
    sleep 10
  done
  l1=$(ms)
  meta=$(hub GET "/v1/clips/$long_id/meta")
  say "stopped $(( (l1 - l0) / 1000 )) s after the press (polled every 10 s): $(printf '%s' "$meta" | jq -c '{startedAt, durationMs, sizeBytes, recording, manual, kept}')"
  say "WebSocket: $(grep -h recordingStopped "$PRIV/ws.log" | head -1)"
  say "hub log: $(sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep 'stopped by itself' | head -1 | sed 's/^.*INFO //')"
  fetch "/v1/clips/$long_id" "$PRIV/long.mp4"
  probe "  long" "$PRIV/long.mp4"
  rm -f "$PRIV/long.mp4"
fi
hub_log
grep -c 'FAILED' "$OUT/qa.txt" > /dev/null && say "" && say "FAILED lines: $(grep -c FAILED "$OUT/qa.txt")"
exit 0
