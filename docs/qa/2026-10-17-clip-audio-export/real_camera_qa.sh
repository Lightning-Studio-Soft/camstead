#!/usr/bin/env bash
# Sound in the hub's video, the card's week, HD card files and an export,
# on the test camera (README here), from the repo root in
# `nix develop .#rust`, holding the shared camera lock for the whole run:
#   app/tool/lock.sh camera docs/qa/2026-10-17-clip-audio-export/real_camera_qa.sh <out dir> <camera host> [minutes]
# CAM_USER (default admin) and CAM_PASS: the camera's login (admin with
# CAM_PASS unset or empty: a reset camera's
# factory login). AUDIO_OFF=1 also switches the camera's own Record audio
# off and on again (its streams then carry no sound) and checks the hub
# follows it. STEPS picks steps (default: week manual audio 247 files).
#
# A fresh hub (--no-cloud) adds the camera as a Reolink. In order, one
# request at a time: the card's week read, one hour changed, read back and
# put back exactly; a 30 s manual recording on sub; with AUDIO_OFF, Record
# audio off, a 12 s recording, on again; 24/7 on sub for <minutes> (4 by
# default) and an export of three whole minutes; last, the card's Standard
# and HD files of its latest day (two searches, each pausing the E1 Pro's
# video ~10 s) and one HD file downloaded and probed. Every file is ffprobed per
# stream. The camera's video and sound are a real home: files go only in
# private/ (gitignored, rule 11) while they're probed, and the hub's data
# is deleted at the end; only numbers go in <out dir>. Never sounds the
# siren. Ports: hub 19243 (UDP 19253, console 19283).
set -uo pipefail
OUT=${1:?out dir}
HOST=${2:?camera host}
MINS=${3:-4}
PASS=${CAM_PASS-}
CAM_USER=${CAM_USER:-admin}
ROOT=$(git rev-parse --show-toplevel)
QA=$ROOT/docs/qa/2026-10-17-clip-audio-export
PRIV=$QA/private/real
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=19243 UDP=19253 DEV=19283
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
# shellcheck source=av.sh
. "$QA/av.sh"
cleanup() {
  [ -n "${cam:-}" ] && hub DELETE "/v1/cameras/$cam" > /dev/null 2>&1
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
  sleep 1
  # Nothing of the home stays behind.
  rm -rf "$PRIV"
}
trap cleanup EXIT
: > "$OUT/qa.txt"
redact() { sed -E 's/[0-9]{1,3}(\.[0-9]{1,3}){3}/<camera>/g'; }
fetch() { curl -ksS "$API$1" -H "Authorization: Bearer $owner" -o "$2"; }
probe() { # label file
  say "$1 | $(streams_of "$2" | tr '\n' '|' | sed 's/|$//; s/|/ | /g') | decode errors $(decode_errors "$2")"
}

start_hub
body=$(jq -cn --arg h "$HOST" --arg p "$PASS" --arg u "$CAM_USER" '{brand:"reolink",host:$h,username:$u,password:$p,name:"QA camera"}')
r=$(hub POST /v1/cameras "$body")
cam=$(printf '%s' "$r" | jq -r .id)
[ -n "$cam" ] && [ "$cam" != null ] || fail "no camera: $(printf '%s' "$r" | jq -c .error)"
wait_online
for _ in $(seq 1 40); do [ "$(hub GET "/v1/cameras/$cam" | jq .capabilities.audio)" = true ] && break; sleep 0.5; done
info=$(hub GET "/v1/cameras/$cam")
say "camera: $(printf '%s' "$info" | jq -r '"\(.model) \(.firmware)"'); streams $(printf '%s' "$info" | jq -c '[.streams[] | "\(.id) \(.width)x\(.height) \(.fps) fps"]'); capabilities.audio $(printf '%s' "$info" | jq .capabilities.audio)"
say "local-recording audio: $(hub GET "/v1/cameras/$cam/local-recording" | jq -c '{plan: .plan.audio, audio}')"
say "the hub: $(cd "$ROOT" && git log -1 --format='%h') + this change"
sleep 5

# ---- the card's week: read, one hour changed, read back, put back ------------------
step_week() {
say ""
say "### the card's week (GetRecV20 / SetRecV20)"
before=$(hub GET "/v1/cameras/$cam/sd-schedule")
printf '%s' "$before" > "$PRIV/sd_before.json"
say "read: $(printf '%s' "$before" | jq -c '{revision, streams, weeks: [.schedule[] | "\(.trigger) \(.hours | gsub("0"; "") | length)h"]}')"
timer=$(printf '%s' "$before" | jq -r '.schedule[] | select(.trigger == "timer") | .hours')
[ -n "$timer" ] || fail "no timer week"
# Sunday 03:00–04:00 (hour 3) flipped.
c=${timer:3:1}; [ "$c" = 1 ] && n=0 || n=1
changed="${timer:0:3}$n${timer:4}"
sleep 2
after=$(hub PUT "/v1/cameras/$cam/sd-schedule" "$(jq -cn --arg r "$(printf '%s' "$before" | jq -r .revision)" --arg h "$changed" '{revision:$r,schedule:[{trigger:"timer",hours:$h}]}')")
say "changed Sunday 03:00 of timer from $c to $n: answer $(printf '%s' "$after" | jq -c '{revision, error}')"
sleep 2
read_back=$(hub GET "/v1/cameras/$cam/sd-schedule")
got=$(printf '%s' "$read_back" | jq -r '.schedule[] | select(.trigger == "timer") | .hours')
others_same=$(jq -n --argjson a "$before" --argjson b "$read_back" '[$a.schedule[] | select(.trigger != "timer")] == [$b.schedule[] | select(.trigger != "timer")]')
[ "$got" = "$changed" ] && say "read back: timer has the change, only hour 3 differs; the other weeks the same: $others_same" ||
  say "FAILED: read back timer $(printf '%s' "$got" | head -c 24)…"
sleep 2
restored=$(hub PUT "/v1/cameras/$cam/sd-schedule" "$(jq -cn --arg r "$(printf '%s' "$read_back" | jq -r .revision)" --arg h "$timer" '{revision:$r,schedule:[{trigger:"timer",hours:$h}]}')")
sleep 2
final=$(hub GET "/v1/cameras/$cam/sd-schedule")
same=$(jq -n --argjson a "$before" --argjson b "$final" '$a == $b')
say "put back: $(printf '%s' "$restored" | jq -c '{revision}'); read again, identical to the first read (revision included): $same"
[ "$same" = true ] || say "FAILED: the card's week isn't as it was"
sleep 5

}

# ---- the card's HD files -------------------------------------------------------------
step_files() {
say ""
say "### the card's files: Standard and HD"
month=$(date +%Y-%m)
days=$(hub GET "/v1/cameras/$cam/recordings/days?month=$month" | jq -c .days)
day=$(printf '%s' "$days" | jq -r 'last // empty')
say "days with recordings in $month: $days"
if [ -n "$day" ]; then
  date_=$(printf '%s-%02d' "$month" "$day")
  sleep 12
  sub=$(hub GET "/v1/cameras/$cam/recordings?date=$date_")
  sleep 12
  hd=$(hub GET "/v1/cameras/$cam/recordings?date=$date_&stream=main")
  same_moments=$(jq -n --argjson s "$sub" --argjson h "$hd" '[$h.recordings[].start] as $hs | [$s.recordings[] | select(.start as $x | $hs | index($x))] | length')
  say "$date_: Standard $(printf '%s' "$sub" | jq '.recordings | length') files, $(printf '%s' "$sub" | jq '[.recordings[].sizeBytes] | add // 0') bytes; HD $(printf '%s' "$hd" | jq '.recordings | length') files, $(printf '%s' "$hd" | jq '[.recordings[].sizeBytes] | add // 0') bytes, all main: $(printf '%s' "$hd" | jq '[.recordings[].stream] | all(. == "main")'); $same_moments of the Standard files start at the same second as an HD one"
  rid=$(printf '%s' "$hd" | jq -r '.recordings | last | .id // empty')
  if [ -n "$rid" ]; then
    sleep 5
    t=$(ms)
    fetch "/v1/cameras/$cam/recordings/$rid" "$PRIV/hd.mp4"
    say "the newest HD file: $(stat -c %s "$PRIV/hd.mp4") bytes in $(( $(ms) - t )) ms; $(ffprobe -v error -select_streams v:0 -show_entries stream=codec_name,width,height -of csv=p=0 "$PRIV/hd.mp4"), $(ffprobe -v error -select_streams a:0 -show_entries stream=codec_name,sample_rate,channels -of csv=p=0 "$PRIV/hd.mp4"), $(ffprobe -v error -show_entries format=duration -of csv=p=0 "$PRIV/hd.mp4") s"
    rm -f "$PRIV/hd.mp4"
  fi
fi
sleep 10

}

# ---- Record audio off and on (the hub follows the camera) ------------------------------
step_audio() {
if [ "${AUDIO_OFF:-0}" = 1 ]; then
  say ""
  say "### the camera's own Record audio"
  ra=""
  for _ in 1 2 3; do
    # The E1 Pro's HTTPS can take a while after SD work: up to three tries.
    ra=$(hub GET "/v1/cameras/$cam/settings/sounds" | jq '.fields[]? | select(.id == "recordAudio") | .value')
    [ -n "$ra" ] && break
    sleep 10
  done
  say "recordAudio is ${ra:-unreadable}"
  if [ "$ra" = true ]; then
    r=$(hub PATCH "/v1/cameras/$cam/settings/sounds" '{"field":"recordAudio","value":false,"expected":true}')
    say "off: $(printf '%s' "$r" | jq -c '[.fields[] | select(.id == "recordAudio") | .value] // .error')"
    for _ in $(seq 1 60); do [ "$(hub GET "/v1/cameras/$cam" | jq .capabilities.audio)" = false ] && break; sleep 0.5; done
    say "capabilities.audio $(hub GET "/v1/cameras/$cam" | jq .capabilities.audio); local-recording audio $(hub GET "/v1/cameras/$cam/local-recording" | jq -c .audio)"
    id=$(hub POST "/v1/cameras/$cam/recording" '{"stream":"sub"}' | jq -r .clip.id)
    sleep 12
    hub DELETE "/v1/cameras/$cam/recording/$id" > /dev/null
    fetch "/v1/clips/$id" "$PRIV/quiet.mp4"
    probe "a 12 s recording with Record audio off" "$PRIV/quiet.mp4"
    rm -f "$PRIV/quiet.mp4"
    hub DELETE "/v1/clips/$id" > /dev/null
    sleep 3
    r=$(hub PATCH "/v1/cameras/$cam/settings/sounds" '{"field":"recordAudio","value":true,"expected":false}')
    say "on again: $(printf '%s' "$r" | jq -c '[.fields[] | select(.id == "recordAudio") | .value] // .error')"
    for _ in $(seq 1 60); do [ "$(hub GET "/v1/cameras/$cam" | jq .capabilities.audio)" = true ] && break; sleep 0.5; done
    say "capabilities.audio $(hub GET "/v1/cameras/$cam" | jq .capabilities.audio)"
    sleep 5
  fi
fi

}

# ---- a manual recording with sound ---------------------------------------------------
step_manual() {
say ""
say "### a manual recording (sub, 30 s)"
r=$(hub POST "/v1/cameras/$cam/recording" '{"stream":"sub"}')
id=$(printf '%s' "$r" | jq -r .clip.id)
say "limits: $(printf '%s' "$r" | jq -c '{limitSeconds, limitBytes}')"
sleep 30
hub DELETE "/v1/cameras/$cam/recording/$id" > /dev/null
meta=$(hub GET "/v1/clips/$id/meta")
say "clip: $(printf '%s' "$meta" | jq -c '{durationMs, sizeBytes, manual}')"
fetch "/v1/clips/$id" "$PRIV/manual.mp4"
probe "manual" "$PRIV/manual.mp4"
rm -f "$PRIV/manual.mp4"
hub DELETE "/v1/clips/$id" > /dev/null
sleep 5

}

# ---- 24/7 on sub, then an export of three whole minutes ---------------------------------
step_247() {
say ""
a0=$(ms)
r=$(plan continuous sub 1)
say "### 24/7 on sub from $(iso "$a0") for $MINS min"
while [ $(( $(ms) - a0 )) -lt $((MINS * 60000)) ]; do
  sleep 30
  say "  $(( ($(ms) - a0) / 1000 ))s: $(hub GET "/v1/cameras/$cam/local-recording" | jq -c '.status | {capturing, stream, waitingSince, reason, segments}')"
done
a1=$(ms)
plan events sub 1 > /dev/null
say "back to events at $(iso "$a1")"
sleep 5
segments "$a0" "$a1"
n=0 prev_end="" holes=0
: > "$PRIV/minutes.tsv"
say "# | start (UTC) | durationMs | hole before ms | streams (type codec first-pts end packets)"
while IFS=$'\t' read -r sid start dur size rec; do
  [ "$rec" = true ] && continue
  n=$((n + 1))
  hole=-
  [ -n "$prev_end" ] && hole=$(( start - prev_end )) && [ "$hole" -gt 0 ] && holes=$((holes + hole))
  prev_end=$((start + dur))
  printf '%s\t%s\t%s\t%s\n' "$n" "$sid" "$start" "$dur" >> "$PRIV/minutes.tsv"
  fetch "/v1/clips/$sid" "$PRIV/seg.mp4"
  probe "$n | $(iso "$start") | $dur | $hole" "$PRIV/seg.mp4"
  rm -f "$PRIV/seg.mp4"
done < "$PRIV/segments.tsv"
say "minutes: $n; holes between them $holes ms"

if [ "$(wc -l < "$PRIV/minutes.tsv")" -ge 3 ]; then
  m1=$(sed -n 1p "$PRIV/minutes.tsv"); m3=$(sed -n 3p "$PRIV/minutes.tsv")
  e_from=$(cut -f3 <<< "$m1"); e_to=$(( $(cut -f3 <<< "$m3") + $(cut -f4 <<< "$m3") ))
  three=$(head -3 "$PRIV/minutes.tsv" | awk -F'\t' '{ s += $4 } END { print s }')
  r=$(hub POST "/v1/cameras/$cam/exports" "{\"from\":\"$(iso "$e_from")\",\"to\":\"$(iso "$e_to")\"}")
  eid=$(printf '%s' "$r" | jq -r .id)
  for _ in $(seq 1 300); do
    st=$(hub GET "/v1/exports/$eid")
    [ "$(printf '%s' "$st" | jq -r .state)" != preparing ] && break
    sleep 0.2
  done
  say ""
  say "### export of minutes 1-3: $(printf '%s' "$st" | jq -c '{state, durationMs, sizeBytes, segments, skippedMs, audio}')"
  say "the three minutes add up to $three ms; the export is $(printf '%s' "$st" | jq .durationMs) ms"
  size=$(printf '%s' "$st" | jq .sizeBytes); half=$((size / 2))
  curl -ksS -r "0-$((half - 1))" "$API/v1/exports/$eid/video" -H "Authorization: Bearer $owner" -o "$PRIV/x1"
  curl -ksS -r "$half-" "$API/v1/exports/$eid/video" -H "Authorization: Bearer $owner" -o "$PRIV/x2"
  fetch "/v1/exports/$eid/video" "$PRIV/export.mp4"
  cat "$PRIV/x1" "$PRIV/x2" | cmp -s - "$PRIV/export.mp4" && say "two Range parts = the whole file ($size bytes)" || say "FAILED: the parts differ"
  probe "export" "$PRIV/export.mp4"
  hub DELETE "/v1/exports/$eid" > /dev/null
  rm -f "$PRIV/x1" "$PRIV/x2" "$PRIV/export.mp4"
fi
}

# The card's files last: their searches and the HD download stall the E1 Pro's
# video for a while (a manual recording right after got nothing, 2026-10-17).
for step in ${STEPS:-week manual audio 247 files}; do "step_$step"; done
hub_log
redact < "$OUT/hub_recorder.log" > "$OUT/hub_recorder.redacted" && mv "$OUT/hub_recorder.redacted" "$OUT/hub_recorder.log"
exit 0
