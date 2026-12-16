#!/usr/bin/env bash
# A test-pattern camera for hub_run.sh when the test camera can't be
# used (README here): mediamtx + ffmpeg (H.264, main 1280x720, sub
# 640x360, 10 fps) behind the fake ONVIF camera, which sees a vehicle every
# 20 s (events). From the repository root, in `nix develop .#rust`:
#   docs/qa/2026-11-18-hub-platforms/linux/pattern_camera.sh <folder> start|stop
# start prints the camera's address (BRAND=onvif, CAM_USER=camstead,
# CAM_PASS=fake-camera-pw); stop ends what start began, by pid.
set -uo pipefail
DIR=${1:?folder}
ROOT=$(git rev-parse --show-toplevel)
RTSP=${RTSP:-8694} ONVIF=${ONVIF:-18165}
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
(cd "$ROOT/hub" && CARGO_INCREMENTAL=0 cargo build -q -p camstead-onvif --example fake_onvif_camera) || exit 1
: > "$DIR/pids"
printf 'logLevel: warn\nrtspAddress: 127.0.0.1:%s\nrtpAddress: :18998\nrtcpAddress: :18999\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\npaths:\n  all_others:\n' "$RTSP" > "$DIR/mediamtx.yml"
(cd "$DIR" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$DIR/mediamtx.log" 2>&1 &
echo $! >> "$DIR/pids"
sleep 3
for s in main:1280x720 sub:640x360; do
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=${s#*:}:rate=10" -c:v libx264 -preset ultrafast \
    -tune zerolatency -g 10 -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$RTSP/${s%%:*}" > "$DIR/ffmpeg-${s%%:*}.log" 2>&1 &
  echo $! >> "$DIR/pids"
done
"$FAKE" "127.0.0.1:$ONVIF" --rtsp "rtsp://127.0.0.1:$RTSP" --events 20 > "$DIR/fake.log" 2>&1 &
echo $! >> "$DIR/pids"
for _ in $(seq 1 10); do grep -q listening "$DIR/fake.log" && break; sleep 1; done
grep -q listening "$DIR/fake.log" || { echo "the fake camera didn't start" >&2; exit 1; }
echo "127.0.0.1:$ONVIF"
