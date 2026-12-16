#!/usr/bin/env bash
# "Use as hub" on, then off, a few times (ADR 0018); README here. From the
# repo root, in `nix develop`, with the hub library built (`make -C app native`):
#   docs/qa/2026-10-13-use-as-hub-off/off_qa.sh <emulator serial> <out dir> [cycles]
# Serves a test-pattern camera (mediamtx + ffmpeg) and a self-hosted helper
# (camstead-selfhost) for away access, runs
# integration_test/use_as_hub_off_test.dart, and keeps the app's and the
# phone hub's logs.
set -uo pipefail
DEVICE=${1:?emulator serial}
OUT=${2:?out dir}
CYCLES=${3:-3}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-13-use-as-hub-off/private
HELPER=${HELPER:-8897}
mkdir -p "$OUT" "$PRIV"
OUT=$(cd "$OUT" && pwd)
pids=()
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done; }
trap cleanup EXIT

# The camera: a test pattern, no real home.
printf 'logLevel: warn\nrtspAddress: :8554\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\npaths:\n  all_others:\n' > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
ffmpeg -loglevel error -re -f lavfi -i testsrc2=size=896x512:rate=10 -c:v libx264 -preset ultrafast \
  -tune zerolatency -g 10 -pix_fmt yuv420p -f rtsp rtsp://127.0.0.1:8554/garden > "$PRIV/ffmpeg.log" 2>&1 &
pids+=($!)

# The helper, which the owner picks as "Camstead cloud" for away access.
(cd "$ROOT/cloud" && PORT=$HELPER DATA_DIR="$PRIV/helper" cargo run -q -p camstead-selfhost) > "$PRIV/helper.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 240); do curl -s -o /dev/null "http://127.0.0.1:$HELPER/health" && break; sleep 0.5; done
curl -s -o /dev/null "http://127.0.0.1:$HELPER/health" || { echo "the helper didn't start ($PRIV/helper.log)"; exit 1; }

adb -s "$DEVICE" logcat -c
cd "$ROOT/app" || exit 1
tool/capture_shots.sh "$DEVICE" "$OUT" integration_test/use_as_hub_off_test.dart \
  --dart-define=RTSP_URL=rtsp://10.0.2.2:8554/garden \
  --dart-define=RENDEZVOUS_URL=http://10.0.2.2:$HELPER \
  --dart-define=DEMO_LIVE_EVENTS=false --dart-define=CYCLES="$CYCLES" \
  --no-uninstall > "$OUT/journey.log" 2>&1
code=$?
echo "journey exit=$code" >> "$OUT/results.txt"
# The app's own lines are in journey.log (a journey's prints go to
# `flutter test`, not logcat). The hub's log is next to its data folder;
# --no-uninstall kept the app for it, so remove the app afterwards.
adb -s "$DEVICE" logcat -d -v time > "$OUT/logcat.txt"
adb -s "$DEVICE" shell run-as com.mycamstead.app cat files/phone-hub.log > "$OUT/phone-hub.log" 2>/dev/null
adb -s "$DEVICE" uninstall com.mycamstead.app > /dev/null 2>&1
cat "$OUT/results.txt"
exit $code
