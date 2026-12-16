#!/usr/bin/env bash
# The v1 Linux run's test-pattern camera (README here): mediamtx + ffmpeg
# (H.264, main 1280x720, sub 640x360, 10 fps) behind the hub's fake ONVIF
# camera (PTZ, presets; a vehicle every EVENTS s). Like
# docs/qa/2026-11-18-hub-platforms/linux/pattern_camera.sh, on this run's
# ports (184xx) and on HOST (default 127.0.0.1; the LAN address for a hub in
# a container). After `cargo build -p camstead-onvif --example
# fake_onvif_camera` in hub/:
#   docs/qa/2026-12-05-v1-final/linux/pattern_camera.sh <folder> start|stop
# start prints the camera's address (login camstead / fake-camera-pw).
set -uo pipefail
DIR=${1:?folder}
ROOT=$(git rev-parse --show-toplevel)
HOST=${HOST:-127.0.0.1} RTSP=${RTSP:-18454} ONVIF=${ONVIF:-18465} EVENTS=${EVENTS:-30}
RTP=$((RTSP + 2)) RTCP=$((RTSP + 3))
mkdir -p "$DIR"
DIR=$(cd "$DIR" && pwd)
case ${2:?start or stop} in
  stop)
    [ -f "$DIR/pids" ] && kill $(cat "$DIR/pids") 2> /dev/null
    rm -f "$DIR/pids"
    exit 0
    ;;
esac
FAKE=$ROOT/hub/target/debug/examples/fake_onvif_camera
[ -x "$FAKE" ] || { echo "build the fake camera first" >&2; exit 1; }
: > "$DIR/pids"
printf 'logLevel: warn\nrtspAddress: %s:%s\nrtpAddress: :%s\nrtcpAddress: :%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\npaths:\n  all_others:\n' "$HOST" "$RTSP" "$RTP" "$RTCP" > "$DIR/mediamtx.yml"
(cd "$DIR" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$DIR/mediamtx.log" 2>&1 &
echo $! >> "$DIR/pids"
sleep 4
for s in main:1280x720 sub:640x360; do
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=${s#*:}:rate=10" -c:v libx264 -preset ultrafast \
    -tune zerolatency -g 10 -pix_fmt yuv420p -f rtsp "rtsp://$HOST:$RTSP/${s%%:*}" > "$DIR/ffmpeg-${s%%:*}.log" 2>&1 &
  echo $! >> "$DIR/pids"
done
"$FAKE" "$HOST:$ONVIF" --rtsp "rtsp://$HOST:$RTSP" --events "$EVENTS" > "$DIR/fake.log" 2>&1 &
echo $! >> "$DIR/pids"
for _ in $(seq 1 10); do grep -q listening "$DIR/fake.log" && break; sleep 1; done
grep -q listening "$DIR/fake.log" || { echo "the fake camera didn't start" >&2; exit 1; }
echo "$HOST:$ONVIF"
