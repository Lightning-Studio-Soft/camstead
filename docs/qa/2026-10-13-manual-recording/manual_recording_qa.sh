#!/usr/bin/env bash
# Manual recording on a fresh hub with a test-pattern camera (README here),
# from the repo root in `nix develop .#rust`:
#   docs/qa/2026-10-13-manual-recording/manual_recording_qa.sh <out dir> [seconds]
#
# The camera is mediamtx + two ffmpeg test patterns with the E1 Pro's
# keyframe intervals: main 1280x720 at 20 fps with a keyframe every 2 s,
# sub 896x512 at 10 fps with one every 1 s. It is added as an `rtsp`
# camera; sub stays connected (warm), main connects on demand.
#
# Each case presses Record (`POST /v1/cameras/{id}/recording`), follows the
# recording over `GET` every 100 ms (when capture began), presses Stop
# after <seconds> (10 by default) and compares the wall time with the
# stored `durationMs` and the MP4's real length (ffprobe):
#   sub     the warm sub stream
#   main    main when nothing watches it (it connects first)
#   main2   main again within 60 s (still connected)
#   stall   sub with the camera's video paused for 4 s in the middle
#           (SIGSTOP on its ffmpeg), as the E1 Pro does under load
# Ports: hub 18743 (UDP 18753, console 18783), RTSP 18754.
set -uo pipefail
OUT=${1:?out dir}
SECS=${2:-10}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-13-manual-recording/private/run
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=18743 UDP=18753 DEV=18783 RTSP=18754
API=https://127.0.0.1:$PORT
pids=()
cleanup() { for p in "${pids[@]}"; do kill -CONT "$p" 2>/dev/null; kill "$p" 2>/dev/null; done; }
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

printf 'logLevel: warn\nrtspAddress: :%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\npaths:\n  all_others:\n' "$RTSP" > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
publish() { # path size fps kbps gop
  ffmpeg -loglevel error -re -f lavfi -i "testsrc2=size=$2:rate=$3" -vf "noise=alls=12:allf=t" -c:v libx264 \
    -preset ultrafast -tune zerolatency -b:v "$4k" -maxrate "$4k" -bufsize "$((2 * $4))k" -g "$5" -keyint_min "$5" \
    -sc_threshold 0 -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$RTSP/$1" > "$PRIV/ffmpeg-$1.log" 2>&1 &
  pids+=($!)
}
publish main 1280x720 20 2000 40
publish sub 896x512 10 500 10
ffmpeg_sub=${pids[-1]}
sleep 2

RUST_LOG=info,str0m=warn "$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hub" --no-cloud \
  --port $PORT --udp-port $UDP --dev-http 127.0.0.1:$DEV run > "$PRIV/hub.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
link=$("$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hub" --port $PORT pair 2>/dev/null |
  grep -o 'camstead://pair?[^ ]*' | head -1)
code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(hub POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | field token)
[ -n "$owner" ] || fail "the owner couldn't pair"
cam=$(hub POST /v1/cameras "{\"brand\":\"rtsp\",\"host\":\"\",\"username\":\"qa\",\"password\":\"test-pattern\",\"name\":\"Porch\",\"mainUrl\":\"rtsp://127.0.0.1:$RTSP/main\",\"subUrl\":\"rtsp://127.0.0.1:$RTSP/sub\"}" | field id)
[ -n "$cam" ] || fail "no camera"
for _ in $(seq 1 40); do [ "$(hub GET "/v1/cameras/$cam" | field status)" = online ] && break; sleep 0.5; done
say "camera $cam: main 1280x720 20 fps keyframe 2 s, sub 896x512 10 fps keyframe 1 s; Stop after ${SECS} s"
say "case | stream | wall ms | capturing after ms | startedAt-press ms | not capturing later ms | durationMs | sizeBytes | frames mp4-seconds"

record() { # case stream [stall]
  local name=$1 stream=$2 stall=${3:-} t0 t1 r id started capture="" body s stalled=0 stall_at=0 waiting=0 now last
  t0=$(ms)
  last=$t0
  r=$(hub POST "/v1/cameras/$cam/recording" "{\"stream\":\"$stream\"}")
  id=$(printf '%s' "$r" | field id)
  [ -n "$id" ] || { say "$name: no recording: $r"; return; }
  printf '%s\n' "$r" > "$OUT/${name}_start.json"
  local end=$((t0 + SECS * 1000))
  while [ "$(ms)" -lt "$end" ]; do
    body=$(hub GET "/v1/cameras/$cam/recording")
    # How long the hub said it wasn't capturing after capture had begun
    # (the camera paused): the time since the previous poll, each time.
    now=$(ms)
    if [ "$(printf '%s' "$body" | flag capturing)" = true ]; then
      [ -n "$capture" ] || capture=$((now - t0))
    elif [ -n "$capture" ]; then
      waiting=$((waiting + now - last))
    fi
    last=$now
    if [ -n "$stall" ] && [ "$stalled" = 0 ] && [ $(( $(ms) - t0 )) -ge 3000 ]; then
      kill -STOP "$ffmpeg_sub"; stalled=1; stall_at=$(ms)
    fi
    if [ "$stalled" = 1 ] && [ $(( $(ms) - stall_at )) -ge 4000 ]; then kill -CONT "$ffmpeg_sub"; stalled=2; fi
    sleep 0.1
  done
  [ "$stalled" = 1 ] && kill -CONT "$ffmpeg_sub"
  r=$(hub DELETE "/v1/cameras/$cam/recording/$id")
  t1=$(ms)
  printf '%s\n' "$r" > "$OUT/${name}_stop.json"
  started=$(printf '%s' "$r" | field startedAt)
  curl -ksS "$API/v1/clips/$id" -H "Authorization: Bearer $owner" -o "$PRIV/$name.mp4"
  s=$(ffprobe -v error -count_packets -select_streams v:0 -show_entries stream=nb_read_packets -show_entries format=duration \
    -of default=nw=1:nk=1 "$PRIV/$name.mp4" | tr '\n' ' ')
  say "$name | $stream | $((t1 - t0)) | ${capture:-n/a} | $(( $(iso_ms "$started") - t0 )) | ~$waiting | $(printf '%s' "$r" | num durationMs) | $(printf '%s' "$r" | num sizeBytes) | $s"
}

sleep 3
record sub sub
sleep 2
record main main
sleep 2
record main2 main
sleep 2
record stall sub stall
sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -E "clip done|recording clip|manual|capturing|no video|fell behind|rtsp: " > "$OUT/hub_recorder.log"
exit 0
