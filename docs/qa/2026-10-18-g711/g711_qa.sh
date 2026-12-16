#!/usr/bin/env bash
# G.711 sound end to end (ADR 0050) on a fresh hub with two test-pattern
# cameras whose sound is G.711 (README here), from the repo root in
# `nix develop .#rust`:
#   docs/qa/2026-10-18-g711/g711_qa.sh <out dir> [seconds of 24/7]
#
# The cameras are mediamtx + ffmpeg test patterns, sound in 20 ms packets
# as cameras send it: a quiet 440 Hz bed, and every 2 s a white frame and a
# 100 ms 1 kHz beep at the same moment.
#   - "Porch" (Tapo-like): main 1280x720 20 fps and sub 640x360 10 fps,
#     both PCMA (A-law) 8 kHz;
#   - "Yard": sub 640x360 10 fps PCMU (µ-law) 8 kHz (Kasa, Hikvision), main
#     1280x720 20 fps PCMU 16 kHz (MStar's).
# Added as `rtsp` cameras to a fresh hub (--no-cloud):
#   - capabilities.audio and the hub's local-recording audio;
#   - live view's sound in headless Chrome (the hub console's soak with
#     audio=1, Porch's sub and Yard's main): Opus packets, the samples
#     played, the beeps and the bed it heard;
#   - 24/7 on sub of both for <seconds> (150 by default), a 20 s manual
#     recording on main of each, a simulated person on each;
#   - every file fetched: ffprobe's streams, sample rate, the beeps against
#     the flashes, the bed's dropouts, a full decode; an export of each
#     camera's first two minutes, fetched in two Range parts and whole;
#   - one of each kind kept in private/files/ for the phones (device_qa.sh).
# Ports: hub 19343 (UDP 19353, console 19383), RTSP 19364 (RTP 19366-19367).
set -uo pipefail
OUT=${1:?out dir}
SECS=${2:-150}
ROOT=$(git rev-parse --show-toplevel)
QA=$ROOT/docs/qa/2026-10-18-g711
PRIV=$QA/private/run
FILES=$QA/private/files
rm -rf "$PRIV" "$FILES"
mkdir -p "$PRIV/hub" "$FILES" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=19343 UDP=19353 DEV=19383 RTSP=19364
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
# shellcheck source=../2026-10-17-clip-audio-export/av.sh
. "$ROOT/docs/qa/2026-10-17-clip-audio-export/av.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
fails=0
check() { # condition-result message
  if [ "$1" = 0 ]; then say "ok: $2"; else say "FAILED: $2"; fails=$((fails + 1)); fi
}

# Its own RTP/RTCP ports: the default 8000/8001 may be another QA camera's.
printf 'logLevel: warn\nrtspAddress: :%s\nrtpAddress: :%s\nrtcpAddress: :%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\npaths:\n  all_others:\n' \
  "$RTSP" $((RTSP + 2)) $((RTSP + 3)) > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
publish() { # path size fps kbps gop audio-codec audio-rate
  local graph="testsrc2=size=$2:rate=$3,drawbox=x=0:y=0:w=iw:h=ih:color=white:t=fill:enable=lt(mod(t\,2)\,0.1),noise=alls=12:allf=t[out0];aevalsrc=exprs=if(lt(mod(t\,2)\,0.1)\,0.5*sin(2*PI*1000*t)\,0.05*sin(2*PI*440*t)):s=$7:c=mono:n=$(($7 / 50))[out1]"
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "$graph" -c:v libx264 -preset ultrafast -tune zerolatency \
    -b:v "$4k" -maxrate "$4k" -bufsize "$((2 * $4))k" -g "$5" -keyint_min "$5" -sc_threshold 0 -pix_fmt yuv420p \
    -c:a "$6" -ar "$7" -ac 1 -f rtsp "rtsp://127.0.0.1:$RTSP/$1" >> "$PRIV/ffmpeg-$1.log" 2>&1 &
  pids+=($!)
}
publish porch_main 1280x720 20 2000 40 pcm_alaw 8000
publish porch_sub 640x360 10 400 10 pcm_alaw 8000
publish yard_main 1280x720 20 2000 40 pcm_mulaw 16000
publish yard_sub 640x360 10 400 10 pcm_mulaw 8000
sleep 2
for p in porch_main porch_sub yard_main yard_sub; do
  say "$p as ffprobe reads it: $(ffprobe -v error -show_entries stream=codec_name,sample_rate,channels -of compact=p=0 "rtsp://127.0.0.1:$RTSP/$p" | tr '\n' ' ')"
done

start_hub
add() { # name main sub
  hub POST /v1/cameras "{\"brand\":\"rtsp\",\"host\":\"\",\"username\":\"qa\",\"password\":\"test-pattern\",\"name\":\"$1\",\"mainUrl\":\"rtsp://127.0.0.1:$RTSP/$2\",\"subUrl\":\"rtsp://127.0.0.1:$RTSP/$3\"}" | jq -r .id
}
porch=$(add Porch porch_main porch_sub)
yard=$(add Yard yard_main yard_sub)
for cam in "$porch" "$yard"; do
  [ -n "$cam" ] && [ "$cam" != null ] || fail "a camera wasn't added"
  wait_online
  for _ in $(seq 1 30); do [ "$(hub GET "/v1/cameras/$cam" | jq .capabilities.audio)" = true ] && break; sleep 0.5; done
done
say "the hub: $(cd "$ROOT" && git log -1 --format='%h') + this change"
say ""
say "### the cameras"
for cam in "$porch" "$yard"; do
  c=$(hub GET "/v1/cameras/$cam")
  say "$(jq -r .name <<< "$c"): capabilities.audio $(jq .capabilities.audio <<< "$c"); local-recording audio $(hub GET "/v1/cameras/$cam/local-recording" | jq -c .audio)"
  [ "$(jq .capabilities.audio <<< "$c")" = true ]
  check $? "$(jq -r .name <<< "$c") has sound"
done
sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep 'camstead_media::source: sound' | sed 's/^.*source: //' | sort -u | tee -a "$OUT/qa.txt"

# ---- live view: headless Chrome, Porch's sub (A-law) and Yard's main (16 kHz µ-law) ----
soak_secs=30
for spec in "$porch:sub" "$yard:main"; do
  google-chrome-stable --headless=new --disable-gpu --no-first-run --user-data-dir="$PRIV/chrome-${spec#*:}" \
    --autoplay-policy=no-user-gesture-required \
    "http://127.0.0.1:$DEV/?soak=${spec#*:}&seconds=$soak_secs&audio=1&camera=${spec%%:*}" > "$PRIV/chrome-${spec#*:}.log" 2>&1 &
  pids+=($!)
done
say ""
say "live view: headless Chrome on the console for ${soak_secs} s (?soak=sub&audio=1 on Porch, ?soak=main&audio=1 on Yard)"

# ---- 24/7, manual recordings, events ---------------------------------------------
a0=$(ms)
for cam in "$porch" "$yard"; do r=$(plan continuous sub 1); done
say "24/7 on sub of both from $(iso "$a0") for ${SECS} s: $(printf '%s' "$r" | jq -c .plan)"
manual_done="" event_done="" porch_manual="" yard_manual=""
while [ $(( $(ms) - a0 )) -lt $((SECS * 1000)) ]; do
  t=$(( ($(ms) - a0) / 1000 ))
  if [ -z "$manual_done" ] && [ "$t" -ge 40 ]; then
    porch_manual=$(hub POST "/v1/cameras/$porch/recording" '{"stream":"main"}' | jq -r .clip.id)
    yard_manual=$(hub POST "/v1/cameras/$yard/recording" '{"stream":"main"}' | jq -r .clip.id)
    sleep 20
    hub DELETE "/v1/cameras/$porch/recording/$porch_manual" > /dev/null
    hub DELETE "/v1/cameras/$yard/recording/$yard_manual" > /dev/null
    say "  ${t}s: a manual recording of 20 s on main of each ($porch_manual, $yard_manual)"
    manual_done=1
  fi
  if [ -z "$event_done" ] && [ "$t" -ge 70 ]; then
    for cam in "$porch" "$yard"; do
      curl -sS -X POST "http://127.0.0.1:$DEV/dev/cameras/$cam/simulate/person?seconds=5" > /dev/null
    done
    say "  ${t}s: a person on each (simulated, 5 s)"
    event_done=1
  fi
  sleep 1
done
a1=$(ms)
for cam in "$porch" "$yard"; do plan events sub 1 > /dev/null; done
say "back to events at $(iso "$a1")"
sleep 3
hub_log

# ---- the viewers ---------------------------------------------------------------------
say ""
say "### live view (second: frames, Opus packets, samples played, concealed, beep / bed / quiet ticks of 20 ms)"
sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | sed -n 's/.*dev report report=//p' | grep '"soak"' | grep -v '"done"' > "$PRIV/soak.jsonl"
for spec in "$porch:sub:Porch" "$yard:main:Yard"; do
  IFS=: read -r id stream name <<< "$spec"
  jq -c --arg id "$id" 'select(.camera == $id)' "$PRIV/soak.jsonl" > "$PRIV/soak-$stream.jsonl"
  jq -r '"\(.second) \(.frames) \(.audio.packets) \(.audio.samples) \(.audio.concealed) \(.audio.beep)/\(.audio.bed)/\(.audio.quiet)"' \
    "$PRIV/soak-$stream.jsonl" > "$OUT/soak_$stream.txt"
  last=$(tail -1 "$PRIV/soak-$stream.jsonl")
  say "$name $stream, the last second: $(jq -c '{second, frames, size, state, audio}' <<< "$last")"
  [ "$(jq '.audio.packets > 1000 and .audio.beep >= 30 and .audio.bed > .audio.beep and .frames > 100' <<< "$last")" = true ]
  check $? "$name: live sound arrives (Opus), the beeps and the bed are heard"
done

# ---- one file's numbers --------------------------------------------------------------
probe() { # label file stream (the publisher it came from, for its reference)
  local label=$1 f=$2 v a s d e rate
  v=$(streams_of "$f" | awk '$1 == "video"')
  a=$(streams_of "$f" | awk '$1 == "audio"')
  rate=$(ffprobe -v error -select_streams a:0 -show_entries stream=sample_rate,channels,codec_tag_string -of csv=p=0 "$f")
  s=$(sync_of "$f")
  d=$(dropouts_of "$f")
  e=$(decode_errors "$f")
  say "$label | video $(cut -d' ' -f2- <<< "$v") | audio $(cut -d' ' -f2- <<< "${a:-none - - - -}") ($rate) | sync $s | dropouts $d | decode errors $e"
  printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$label" "$v" "$a" "$s" "$e" "$3" >> "$PRIV/probes.tsv"
}
fetch() { curl -ksS "$API$1" -H "Authorization: Bearer $owner" -o "$2"; }
: > "$PRIV/probes.tsv"
say ""
say "per file: video codec first-pts end packets | audio codec first-pts end packets (rate, channels, tag) | sync flashes beeps mean-ms max-ms | dropouts n s | decode errors"

# ---- the references: ffmpeg's own RTSP client on each stream (each publisher
# declares its sound a little after its picture: hub/AGENTS.md, Traps) -----------
for p in porch_main porch_sub yard_main yard_sub; do
  ffmpeg -nostdin -loglevel error -rtsp_transport tcp -i "rtsp://127.0.0.1:$RTSP/$p" -t 20 -c:v copy -c:a pcm_s16le -f mov "$PRIV/ref-$p.mov"
  probe "reference: ffmpeg's RTSP client, 20 s of $p" "$PRIV/ref-$p.mov" "$p"
done

for spec in "$porch:Porch:porch" "$yard:Yard:yard"; do
  IFS=: read -r cam name key <<< "$spec"
  say ""
  say "### $name"
  segments "$a0" "$a1"
  n=0
  : > "$PRIV/minutes-$key.tsv"
  while IFS=$'\t' read -r id start dur size rec; do
    [ "$rec" = true ] && continue
    n=$((n + 1))
    fetch "/v1/clips/$id" "$PRIV/seg.mp4"
    printf '%s\t%s\t%s\t%s\n' "$n" "$id" "$start" "$dur" >> "$PRIV/minutes-$key.tsv"
    probe "$name minute $n ($(iso "$start"), ${dur} ms)" "$PRIV/seg.mp4" "${key}_sub"
    [ "$n" = 2 ] && cp "$PRIV/seg.mp4" "$FILES/${key}_minute.mp4"
    rm -f "$PRIV/seg.mp4"
  done < "$PRIV/segments.tsv"
  manual=$porch_manual
  [ "$cam" = "$yard" ] && manual=$yard_manual
  fetch "/v1/clips/$manual" "$FILES/${key}_manual_main.mp4"
  say "$name manual recording (main, 20 s): $(hub GET "/v1/clips/$manual/meta" | jq -c '{durationMs, sizeBytes, manual}')"
  probe "$name manual (main)" "$FILES/${key}_manual_main.mp4" "${key}_main"
  event=$(hub GET "/v1/clips?cameraId=$cam&limit=10" | jq -r '[.clips[] | select(.manual == false)][0].id')
  fetch "/v1/clips/$event" "$FILES/${key}_event.mp4"
  say "$name event clip (person): $(hub GET "/v1/clips/$event/meta" | jq -c '{durationMs, sizeBytes, kinds}')"
  probe "$name event" "$FILES/${key}_event.mp4" "${key}_sub"
  # The first two whole minutes, exported.
  m1=$(sed -n 2p "$PRIV/minutes-$key.tsv"); m2=$(sed -n 3p "$PRIV/minutes-$key.tsv")
  e_from=$(cut -f3 <<< "$m1"); e_to=$(( $(cut -f3 <<< "$m2") + $(cut -f4 <<< "$m2") ))
  r=$(hub POST "/v1/cameras/$cam/exports" "{\"from\":\"$(iso "$e_from")\",\"to\":\"$(iso "$e_to")\"}")
  xid=$(jq -r .id <<< "$r")
  for _ in $(seq 1 300); do
    st=$(hub GET "/v1/exports/$xid")
    [ "$(jq -r .state <<< "$st")" != preparing ] && break
    sleep 0.2
  done
  say "$name export of minutes 2-3: $(jq -c '{state, durationMs, sizeBytes, segments, skippedMs, audio}' <<< "$st")"
  size=$(jq .sizeBytes <<< "$st"); half=$((size / 2))
  curl -ksS -r "0-$((half - 1))" "$API/v1/exports/$xid/video" -H "Authorization: Bearer $owner" -o "$PRIV/x1"
  curl -ksS -r "$half-" "$API/v1/exports/$xid/video" -H "Authorization: Bearer $owner" -o "$PRIV/x2"
  fetch "/v1/exports/$xid/video" "$FILES/${key}_export.mp4"
  cat "$PRIV/x1" "$PRIV/x2" | cmp -s - "$FILES/${key}_export.mp4"
  check $? "$name: the export in two Range parts is the whole file ($size bytes)"
  [ "$(jq .audio <<< "$st")" = true ]
  check $? "$name: the export has sound"
  probe "$name export" "$FILES/${key}_export.mp4" "${key}_sub"
  rm -f "$PRIV/x1" "$PRIV/x2"
done

# ---- the verdicts --------------------------------------------------------------------
say ""
# Every hub file has G.711 at the camera's rate, its beeps in step (within
# 60 ms of ffmpeg's own client: a 10 fps flash is on a 100 ms grid), and no
# decode error.
awk -F'\t' '$1 !~ /^reference/ {
    split($3, a, " "); split($4, s, " ");
    if (a[2] !~ /^pcm_(alaw|mulaw)$/) { print "no G.711 in " $1; bad++ }
    if (s[2] + 0 < 3) { print "fewer than 3 beeps matched in " $1; bad++ }
    if ($5 != "0") { print "decode errors in " $1; bad++ }
  } END { exit bad > 0 }' "$PRIV/probes.tsv" | tee -a "$OUT/qa.txt"
check "${PIPESTATUS[0]}" "every file has G.711 sound with its beeps and decodes without an error"
awk -F'\t' '$1 ~ /^reference/ { split($4, s, " "); ref[$6] = s[3]; next }
  { split($4, s, " "); d = s[3] - ref[$6]; if (d < -60 || d > 60) { print $1 ": beep - flash " s[3] " ms, its stream (" $6 ") " ref[$6] " ms"; bad++ } }
  END { exit bad > 0 }' "$PRIV/probes.tsv" | tee -a "$OUT/qa.txt"
check "${PIPESTATUS[0]}" "every file's beeps within 60 ms of where ffmpeg's own client hears them on that stream"
ls -l "$FILES" | tail -n +2 | awk '{ print "kept: " $NF " (" $5 " bytes)" }' | tee -a "$OUT/qa.txt"
say ""
say "failures: $fails"
exit "$fails"
