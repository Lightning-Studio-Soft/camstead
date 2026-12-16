#!/usr/bin/env bash
# The final Linux pass's test cameras (README here): one mediamtx and three
# of the hub's fake ONVIF cameras (PTZ, presets), test patterns only:
#   pattern  testsrc2 with a 1 kHz tone, loud for 2 s every 15 s, quiet
#            between (G.711 A-law): sound alerts; a vehicle every EVENTS s
#   box      a white square moving in the picture's left third, nothing
#            else moves (no camera events): the hub's motion zones
#   ai       a still of the camstead-ai test fixture (person.jpg); a
#            vehicle every EVENTS s, so the hub samples it: local AI
# Each has /main (1280x720) and /sub (640x360) at 10 fps, H.264. After
# `cargo build -p camstead-onvif --example fake_onvif_camera` in hub/:
#   cameras.sh <folder> start|stop
# start prints the three ONVIF addresses (login camstead / fake-camera-pw).
set -uo pipefail
DIR=${1:?folder}
ROOT=$(git rev-parse --show-toplevel)
HOST=${HOST:-127.0.0.1} RTSP=${RTSP:-18454} ONVIF=${ONVIF:-18465} EVENTS=${EVENTS:-30}
mkdir -p "$DIR"; DIR=$(cd "$DIR" && pwd)
if [ "${2:?start or stop}" = stop ]; then
  [ -f "$DIR/pids" ] && kill $(cat "$DIR/pids") 2> /dev/null
  rm -f "$DIR/pids"; exit 0
fi
FAKE=$ROOT/hub/target/debug/examples/fake_onvif_camera
[ -x "$FAKE" ] || { echo "build the fake camera first" >&2; exit 1; }
: > "$DIR/pids"
printf 'logLevel: warn\nrtspAddress: %s:%s\nrtpAddress: :%s\nrtcpAddress: :%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\npaths:\n  all_others:\n' \
  "$HOST" "$RTSP" $((RTSP + 2)) $((RTSP + 3)) > "$DIR/mediamtx.yml"
(cd "$DIR" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$DIR/mediamtx.log" 2>&1 &
echo $! >> "$DIR/pids"
sleep 4
h264=(-c:v libx264 -preset ultrafast -tune zerolatency -g 10 -pix_fmt yuv420p)
tone="aevalsrc='(if(lt(mod(t\,15)\,2)\,0.8\,0.003))*sin(2*PI*1000*t)':s=8000"
publish() { # <path> <size> <ffmpeg input and filter args…>
  local path=$1 size=$2; shift 2
  ffmpeg -nostdin -loglevel error -re "$@" -f rtsp "rtsp://$HOST:$RTSP/$path" > "$DIR/ffmpeg-${path//\//-}.log" 2>&1 &
  echo $! >> "$DIR/pids"
}
for s in main:1280x720 sub:640x360; do
  n=${s%%:*} z=${s#*:} w=${z%x*} hh=${z#*x}
  publish "pattern/$n" "$z" -f lavfi -i "testsrc2=size=$z:rate=10" -f lavfi -i "$tone" \
    -map 0:v -map 1:a "${h264[@]}" -c:a pcm_alaw -ar 8000 -ac 1
  b=$((w / 10))
  publish "box/$n" "$z" -f lavfi -i "color=c=0x404850:s=$z:r=10" -f lavfi -i "color=c=white:s=${b}x${b}:r=10" \
    -filter_complex "[0][1]overlay=x='$((w / 30))+$((w / 6))*(1+sin(2*t))/2':y='$((hh / 3))+$((hh / 6))*sin(3*t)'" "${h264[@]}"
  publish "ai/$n" "$z" -loop 1 -re -i "$ROOT/hub/crates/camstead-ai/tests/fixtures/person.jpg" \
    -vf "scale=$w:$hh:force_original_aspect_ratio=decrease,pad=$w:$hh:(ow-iw)/2:(oh-ih)/2,fps=10" "${h264[@]}"
done
i=0
for cam in pattern:--events:$EVENTS box ai:--events:$EVENTS; do
  name=${cam%%:*} port=$((ONVIF + i)); i=$((i + 1))
  extra=(); [ "$cam" != "$name" ] && extra=(--events "${cam##*:}")
  "$FAKE" "$HOST:$port" --rtsp "rtsp://$HOST:$RTSP/$name" "${extra[@]}" > "$DIR/fake-$name.log" 2>&1 &
  echo $! >> "$DIR/pids"
done
sleep 3
for name in pattern box ai; do
  grep -q listening "$DIR/fake-$name.log" || { echo "the $name camera didn't start" >&2; exit 1; }
  grep -o 'listening [^ ]*' "$DIR/fake-$name.log" | sed "s/^listening /$name /"
done
