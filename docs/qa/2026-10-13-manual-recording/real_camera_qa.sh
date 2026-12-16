#!/usr/bin/env bash
# Manual recording on the owner's real camera, still and while it pans
# (README here), from the repo root in `nix develop .#rust`:
#   docs/qa/2026-10-13-manual-recording/real_camera_qa.sh <out dir> <camera host> [seconds]
# CAM_USER (default admin) and CAM_PASS: the camera's login (admin with an
# empty CAM_PASS: a reset camera's factory login).
#
# A fresh hub (--no-cloud) adds the camera as a Reolink. Each case presses
# Record, follows it over GET every 100 ms, pans the camera in the middle
# (PTZ left then right, about 1.5 s each) in the *_pan cases, presses Stop
# after <seconds> (10 by default) and compares the wall time with the stored
# durationMs and the MP4's real length (ffprobe). The MP4s are frames of a
# real home: they stay in private/ (gitignored, rule 11); only the numbers
# go in <out dir>. Never sounds the siren. Ports: hub 18843 (UDP 18853,
# console 18883).
set -uo pipefail
OUT=${1:?out dir}
HOST=${2:?camera host}
SECS=${3:-10}
PASS=${CAM_PASS-}
CAM_USER=${CAM_USER:-admin}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-13-manual-recording/private/real
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=18843 UDP=18853 DEV=18883
API=https://127.0.0.1:$PORT
pids=()
cleanup() {
  [ -n "${cam:-}" ] && hub DELETE "/v1/cameras/$cam" > /dev/null 2>&1
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
}
trap cleanup EXIT
: > "$OUT/qa.txt"
say() { printf '%s\n' "$*" | tee -a "$OUT/qa.txt"; }
fail() { say "FAILED: $*"; exit 1; }
hub() { # method path [json]: as the hub's owner
  curl -ksS -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" -H 'content-type: application/json' ${3:+-d "$3"}
}
field() { grep -o "\"$1\":\"[^\"]*\"" | head -1 | cut -d'"' -f4; }
num() { grep -o "\"$1\":[0-9]*" | head -1 | cut -d: -f2; }
flag() { grep -o "\"$1\":[a-z]*" | head -1 | cut -d: -f2; }
ms() { date +%s%3N; }
iso_ms() { date -d "$1" +%s%3N; }

(cd "$ROOT/hub" && cargo build -q -p camstead-hub) || exit 1
RUST_LOG=info,str0m=warn "$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hub" --no-cloud \
  --port $PORT --udp-port $UDP --dev-http 127.0.0.1:$DEV run > "$PRIV/hub.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
link=$("$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hub" --port $PORT pair 2>/dev/null |
  grep -o 'camstead://pair?[^ ]*' | head -1)
code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(hub POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | field token)
[ -n "$owner" ] || fail "the owner couldn't pair"
body=$(jq -n --arg h "$HOST" --arg p "$PASS" --arg u "$CAM_USER" '{brand:"reolink",host:$h,username:$u,password:$p,name:"QA camera"}')
r=$(hub POST /v1/cameras "$body")
cam=$(printf '%s' "$r" | field id)
[ -n "$cam" ] || fail "no camera: $(printf '%s' "$r" | head -c 300)"
for _ in $(seq 1 60); do [ "$(hub GET "/v1/cameras/$cam" | field status)" = online ] && break; sleep 0.5; done
say "camera $(hub GET "/v1/cameras/$cam" | field model) at $HOST, status $(hub GET "/v1/cameras/$cam" | field status); Stop after ${SECS} s"
say "case | stream | wall ms | capturing after ms | not capturing later ms | durationMs | sizeBytes | frames mp4-seconds"

pan() { # direction seconds: a move every 0.5 s, then stop
  local until=$(( $(ms) + $2 * 1000 ))
  while [ "$(ms)" -lt "$until" ]; do
    hub POST "/v1/cameras/$cam/ptz" "{\"action\":\"move\",\"direction\":\"$1\",\"speed\":32}" > /dev/null
    sleep 0.5
  done
  hub POST "/v1/cameras/$cam/ptz" '{"action":"stop"}' > /dev/null
}

record() { # case stream [pan]
  local name=$1 stream=$2 panning=${3:-} t0 t1 r id capture="" body s waiting=0 now last panned=0 panner=""
  t0=$(ms)
  last=$t0
  r=$(hub POST "/v1/cameras/$cam/recording" "{\"stream\":\"$stream\"}")
  id=$(printf '%s' "$r" | field id)
  [ -n "$id" ] || { say "$name: no recording: $r"; return; }
  local end=$((t0 + SECS * 1000))
  while [ "$(ms)" -lt "$end" ]; do
    body=$(hub GET "/v1/cameras/$cam/recording")
    now=$(ms)
    if [ "$(printf '%s' "$body" | flag capturing)" = true ]; then
      [ -n "$capture" ] || capture=$((now - t0))
    elif [ -n "$capture" ]; then
      waiting=$((waiting + now - last))
    fi
    last=$now
    # Pan in the middle: left, then right (in the background, so polling
    # goes on).
    if [ -n "$panning" ] && [ "$panned" = 0 ] && [ $((now - t0)) -ge 2500 ]; then
      (pan left 2; pan right 2) &
      panner=$!
      panned=1
    fi
    sleep 0.1
  done
  # Only the pan: a bare wait would wait for the hub too.
  [ -n "$panner" ] && wait "$panner"
  r=$(hub DELETE "/v1/cameras/$cam/recording/$id")
  t1=$(ms)
  curl -ksS "$API/v1/clips/$id" -H "Authorization: Bearer $owner" -o "$PRIV/$name.mp4"
  s=$(ffprobe -v error -count_packets -select_streams v:0 -show_entries stream=nb_read_packets -show_entries format=duration \
    -of default=nw=1:nk=1 "$PRIV/$name.mp4" | tr '\n' ' ')
  say "$name | $stream | $((t1 - t0)) | ${capture:-n/a} | ~$waiting | $(printf '%s' "$r" | num durationMs) | $(printf '%s' "$r" | num sizeBytes) | $s"
}

sleep 3
record sub_still sub
sleep 3
record sub_pan sub pan
sleep 3
record main_still main
sleep 3
record main_pan main pan
sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -E "clip done|manual|capturing|no video|fell behind|rtsp: |no frames" \
  | sed -E 's/[0-9]{1,3}(\.[0-9]{1,3}){3}/<camera>/g' > "$OUT/hub_recorder.log"
exit 0
