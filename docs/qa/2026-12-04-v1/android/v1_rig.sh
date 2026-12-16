#!/usr/bin/env bash
# The Android v1 run's rig on this machine (README here): a test-pattern
# camera (mediamtx + ffmpeg behind the fake ONVIF camera, a vehicle every
# 20 s) and the `dev` pre-release's Linux hub, all on ports 185xx.
# From the repository root, in `nix develop .#rust` (ffmpeg, cargo):
#   docs/qa/2026-12-04-v1/android/v1_rig.sh camera start|stop
#   docs/qa/2026-12-04-v1/android/v1_rig.sh hub start|stop|pair
# HUB: the hub binary (default: private/hub/camstead-hub-*/camstead-hub).
# State and logs go in private/rig/ (gitignored). Stops by pid only.
set -uo pipefail
ROOT=$(git rev-parse --show-toplevel)
HERE=$ROOT/docs/qa/2026-12-04-v1/android
R=$HERE/private/rig
mkdir -p "$R"
RTSP=18554 ONVIF=18565 PORT=18543 UDP=18555 DEV=127.0.0.1:18581
CLOUD=${CLOUD:-https://api-dev.mycamstead.com}
HUB=${HUB:-$(ls "$HERE"/private/hub/camstead-hub-*/camstead-hub | head -1)}
stop() { [ -f "$R/$1.pids" ] && kill $(cat "$R/$1.pids") 2> /dev/null; rm -f "$R/$1.pids"; }
case "${1:?camera or hub} ${2:?start, stop or pair}" in
  "camera stop") stop camera ;;
  "camera start")
    stop camera
    FAKE=$ROOT/hub/target/debug/examples/fake_onvif_camera
    [ -x "$FAKE" ] || (cd "$ROOT/hub" && CARGO_INCREMENTAL=0 cargo build -q -p camstead-onvif --example fake_onvif_camera) || exit 1
    printf 'logLevel: warn\nrtspAddress: 127.0.0.1:%s\nrtpAddress: :18596\nrtcpAddress: :18597\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\npaths:\n  all_others:\n' "$RTSP" > "$R/mediamtx.yml"
    (cd "$R" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$R/mediamtx.log" 2>&1 &
    echo $! >> "$R/camera.pids"
    for _ in $(seq 1 60); do (exec 3<>/dev/tcp/127.0.0.1/$RTSP) 2> /dev/null && break; sleep 1; done
    # The E1 Pro's shape: main 1280x720 20 fps (keyframe 2 s), sub 896x512 10 fps (1 s).
    for s in main:1280x720:20:40 sub:896x512:10:10; do
      IFS=: read -r name size rate gop <<< "$s"
      ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=$size:rate=$rate" -c:v libx264 -preset ultrafast \
        -tune zerolatency -g "$gop" -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$RTSP/$name" > "$R/ffmpeg-$name.log" 2>&1 &
      echo $! >> "$R/camera.pids"
    done
    "$FAKE" "127.0.0.1:$ONVIF" --rtsp "rtsp://127.0.0.1:$RTSP" --events 20 > "$R/fake.log" 2>&1 &
    echo $! >> "$R/camera.pids"
    for _ in $(seq 1 10); do grep -q listening "$R/fake.log" && break; sleep 1; done
    grep -q listening "$R/fake.log" || { echo "the fake camera didn't start" >&2; exit 1; }
    echo "camera: 127.0.0.1:$ONVIF (ONVIF; user camstead, password fake-camera-pw)"
    ;;
  "hub stop") stop hub ;;
  "hub start")
    stop hub
    "$HUB" --data-dir "$R/hubdata" --port "$PORT" --udp-port "$UDP" --dev-http "$DEV" --cloud-url "$CLOUD" run > "$R/hub.log" 2>&1 &
    echo $! > "$R/hub.pids"
    for _ in $(seq 1 20); do curl -sk -o /dev/null --max-time 1 "https://127.0.0.1:$PORT/v1/hub" && break; sleep 1; done
    curl -sk -o /dev/null -w 'hub: HTTP %{http_code} on '"$PORT"'\n' --max-time 2 "https://127.0.0.1:$PORT/v1/hub"
    ;;
  "hub pair")
    "$HUB" --data-dir "$R/hubdata" --port "$PORT" pair 2>&1 | grep -oE 'camstead://[^ ]+' | head -1
    ;;
  *) echo "usage: $0 camera|hub start|stop|pair" >&2; exit 2 ;;
esac
