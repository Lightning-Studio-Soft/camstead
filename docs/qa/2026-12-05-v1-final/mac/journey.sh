#!/bin/bash
# On the Mac (README here): a desktop integration test with the fake ONVIF
# camera and its test pattern on the Mac's own LAN address, in the app
# sources at ~/camstead-v1/app-src (run_journey.sh ships them).
#   journey.sh <out dir> <test file> [extra flutter test arguments]
# While the test runs: at "CAMSTEAD_STEP hidden" it checks the hub still
# answers on the LAN and that the app runs, then opens the app again as
# Finder or the Dock would (`open`), which must bring its window back.
# PATTERN=scene plays fakes/scene_{main,sub}.h264 (CC0 photos; README here).
# Stops what it started by pid. Test patterns only.
set -uo pipefail
OUT=${1:?out dir}; TEST=${2:?test file}; shift 2
V1=$HOME/camstead-v1
APP=$V1/app-src/app
F=$V1/fakes
export DEVELOPER_DIR=/Applications/Xcode-27.1.app/Contents/Developer
# CocoaPods (Homebrew) for the plugins, which wants a UTF-8 locale.
export PATH=/opt/homebrew/bin:$PATH LANG=en_US.UTF-8
FLUTTER=$HOME/fvm/versions/3.47.5/bin/flutter
IP=$(ipconfig getifaddr en0)
# CAMERA_IP=127.0.0.1: the camera on loopback (macOS asks no Local Network
# permission for it); default the Mac's LAN address.
CAM=${CAMERA_IP:-$IP}
mkdir -p "$OUT"; OUT=$(cd "$OUT" && pwd)
rm -f "$OUT"/link "$OUT"/*.png
pids=()
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done; }
trap cleanup EXIT
# PATTERN=scene: the CC0 photos (dogs, a man, a truck) for the local AI.
P=${PATTERN:-}; P=${P:+${P}_}
"$F/pattern_rtsp" 18575 "main=$F/${P}main.h264:20" "sub=$F/${P}sub.h264:10" > "$OUT/pattern.log" 2>&1 & pids+=($!)
"$F/fake_onvif_camera" "0.0.0.0:18145" --rtsp "rtsp://$CAM:18575" --events 10 > "$OUT/fake.log" 2>&1 & pids+=($!)
sleep 2
echo "fake camera at $CAM:18145 ($(head -1 "$OUT/fake.log")); from this shell: HTTP $(curl -s -o /dev/null -w "%{http_code}" --max-time 5 -X POST "http://$CAM:18145/onvif/device_service")"
(
  # The window closed: the hub keeps answering, then the app is opened again.
  while ! grep -q 'CAMSTEAD_STEP hidden' "$OUT/test.log" 2>/dev/null; do sleep 1; done
  sleep 2
  echo "HOST hidden: app runs $(pgrep -f "Products/Debug/.*\.app/Contents/MacOS/" > /dev/null && echo yes || echo no), hub on $IP:8443 HTTP $(curl -sk -o /dev/null -w '%{http_code}' --max-time 5 "https://$IP:8443/v1/hub")"
  # shellcheck disable=SC2009 # (the path, not a pid)
  bundle=$(ps -axo command= | grep -o "/[^ ]*/Products/Debug/[^/]*\.app" | head -1)
  sleep 3
  open "$bundle" && echo "HOST opened $bundle again"
) >> "$OUT/host.log" 2>&1 & pids+=($!)
cd "$APP" && "$FLUTTER" test "integration_test/$TEST" -d macos \
  --dart-define-from-file=env/qa.json --dart-define=CAMERA_HOST="$CAM:18145" \
  --dart-define=LINK_FILE="$OUT/link" --dart-define=SHOT_DIR="$OUT/shots" "$@" > "$OUT/test.log" 2>&1
rc=$?
echo "flutter test exit $rc: $(grep -E 'All tests passed|Some tests failed|tests? failed' "$OUT/test.log" | tail -1)"
exit $rc
