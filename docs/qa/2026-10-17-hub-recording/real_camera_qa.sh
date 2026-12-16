#!/usr/bin/env bash
# Recording to the hub (ADR 0036) on the test camera (README here), from
# the repo root in `nix develop .#rust`, holding the shared camera lock for
# the whole run:
#   app/tool/lock.sh camera docs/qa/2026-10-17-hub-recording/real_camera_qa.sh <out dir> <camera host> [minutes]
# CAM_USER (default admin) and CAM_PASS: the camera's login (admin with
# CAM_PASS unset or empty: a reset camera's
# factory login).
#
# A fresh hub (--no-cloud) adds the camera as a Reolink, reads the SD card's
# day once (a search pauses the E1 Pro's video), records 24/7 on the sub
# stream for <minutes> (10 by default) while asking the hub how it goes
# every 30 s (one request at a time), switches back to events, then fetches
# and ffprobes every segment and reads the day's timeline with the card.
# The segments are frames of a real home: they stay in private/ (gitignored,
# rule 11) only while ffprobe reads them, and the hub's data is deleted at
# the end; only the numbers go in <out dir>. Never sounds the siren.
# Ports: hub 19043 (UDP 19053, console 19083).
set -uo pipefail
OUT=${1:?out dir}
HOST=${2:?camera host}
MINS=${3:-10}
PASS=${CAM_PASS-}
CAM_USER=${CAM_USER:-admin}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-17-hub-recording/private/real
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=19043 UDP=19053 DEV=19083
# shellcheck source=lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() {
  [ -n "${cam:-}" ] && hub DELETE "/v1/cameras/$cam" > /dev/null 2>&1
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
  sleep 1
  # Nothing of the home stays behind.
  rm -rf "$PRIV/hub"
}
trap cleanup EXIT
: > "$OUT/qa.txt"
redact() { sed -E 's/[0-9]{1,3}(\.[0-9]{1,3}){3}/<camera>/g'; }

start_hub
body=$(jq -cn --arg h "$HOST" --arg p "$PASS" --arg u "$CAM_USER" '{brand:"reolink",host:$h,username:$u,password:$p,name:"QA camera"}')
r=$(hub POST /v1/cameras "$body")
cam=$(printf '%s' "$r" | jq -r .id)
[ -n "$cam" ] && [ "$cam" != null ] || fail "no camera: $(printf '%s' "$r" | jq -c .error)"
wait_online
info=$(hub GET "/v1/cameras/$cam")
rec=$(hub GET "/v1/cameras/$cam/local-recording")
say "camera: $(printf '%s' "$info" | jq -r '"\(.model) \(.firmware)"'); streams $(printf '%s' "$info" | jq -c '[.streams[] | "\(.id) \(.width)x\(.height) \(.fps) fps"]'); singleStream $(printf '%s' "$rec" | jq .singleStream); sdCard $(printf '%s' "$info" | jq .capabilities.sdCard)"
say "the hub: $(cd "$ROOT" && git log -1 --format='%h' ) + this change"
today=$(date -u +%F)

# The card's day, once, before recording (its search pauses the video).
t=$(ms)
sd0=$(hub GET "/v1/cameras/$cam/timeline?date=$today&sources=sd")
say "SD card before: $(printf '%s' "$sd0" | jq -c .sources.sd), $(printf '%s' "$sd0" | jq '[.items[] | select(.source == "sd")] | length') recordings today, read in $(( $(ms) - t )) ms"
sleep 15

# ---- 24/7 on sub ----------------------------------------------------------------
a0=$(ms)
r=$(plan continuous sub 1)
say "24/7 on sub from $(iso "$a0") for $MINS min: $(printf '%s' "$r" | jq -c .plan)"
while [ $(( $(ms) - a0 )) -lt $((MINS * 60000)) ]; do
  sleep 30
  st=$(hub GET "/v1/cameras/$cam/local-recording" | jq -c '.status | {capturing, stream, waitingSince, reason, segments, bytes}')
  say "  $(( ($(ms) - a0) / 1000 ))s: $st"
done
a1=$(ms)
r=$(plan events sub 1)
say "back to events at $(iso "$a1"): $(printf '%s' "$r" | jq -c .plan)"
sleep 3
hub_log
redact < "$OUT/hub_recorder.log" > "$OUT/hub_recorder.redacted" && mv "$OUT/hub_recorder.redacted" "$OUT/hub_recorder.log"

check_segments real "$a0" "$a1"
say ""
say "gaps the hub logged:"
gaps_of "$today" | tee -a "$OUT/qa.txt"
say ""
# The whole day: the hub's segments and the card's recordings together.
timeline_summary "$today" > /dev/null
t=$(cat "$OUT/timeline_$today.json")
runs=$(printf '%s' "$t" | jq '[.items[] | select(.source == "continuous")] | length')
segs=$(printf '%s' "$t" | jq '[.items[] | select(.source == "continuous") | .segments] | add // 0')
sd=$(printf '%s' "$t" | jq '[.items[] | select(.source == "sd")] | length')
sd_in=$(printf '%s' "$t" | jq --arg a "$(iso "$a0")" --arg b "$(iso "$a1")" \
  '[.items[] | select(.source == "sd" and .end > $a and .start < $b)] | length')
say "timeline $today: sources $(printf '%s' "$t" | jq -c .sources); $runs continuous runs ($segs segments), $sd SD recordings ($sd_in during the 24/7 run)"
printf '%s' "$t" | jq -r --arg a "$(iso $((a0 - 600000)))" '.items[] | select(.end > $a) |
  "  \(.source) \(.start) → \(.end)\(if .source == "continuous" then " \(.segments) segments" else "" end)\(if .source == "gap" then " \(.reason)" else "" end)"' |
  tee -a "$OUT/qa.txt"
# The timeline's answer names recordings by their path on the card: kept
# for the numbers above only.
rm -f "$OUT/timeline_$today.json"
[ "$runs" -ge 1 ] || fail "no continuous video on the timeline"
exit 0
