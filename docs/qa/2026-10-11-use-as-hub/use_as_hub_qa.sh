#!/usr/bin/env bash
# "Use as hub" (ADR 0018) on an Android emulator; README here. From the repo
# root, in `nix develop`, with the hub library built (`make -C app native`):
#   docs/qa/2026-10-11-use-as-hub/use_as_hub_qa.sh <emulator serial> <out dir>
# On this machine it serves a test-pattern camera (mediamtx + ffmpeg) and a
# self-hosted helper (camstead-selfhost), runs the journey
# (integration_test/use_as_hub_test.dart), then checks the hub from outside
# the phone:
#  1. its home-network address answers (the emulator forwards a host port to
#     the phone's own address, not loopback);
#  2. another "phone" (hub/examples/remote_probe) pairs there and reaches it
#     through the helper (away access);
#  3. it keeps answering with the app in the background;
#  4. after a reboot it's back without opening the app;
#  5. so it is after an app update.
set -uo pipefail
DEVICE=${1:?emulator serial}
OUT=${2:?out dir}
ROOT=$(git rev-parse --show-toplevel)
QA=$ROOT/docs/qa/2026-10-11-use-as-hub
PRIV=$QA/private
HELPER=8797
FWD=18447
mkdir -p "$OUT" "$PRIV"
OUT=$(cd "$OUT" && pwd)
pids=()
cleanup() {
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
  adb -s "$DEVICE" emu redir del tcp:$FWD >/dev/null 2>&1
}
trap cleanup EXIT
say() { printf '%s\n' "$*" | tee -a "$OUT/results.txt"; }
hub_id() { curl -sk --max-time 3 "https://127.0.0.1:$FWD/v1/hub" | sed -n 's/.*"id":"\([^"]*\)".*/\1/p'; }
: > "$OUT/results.txt"

# The camera: a test pattern, no real home.
printf 'logLevel: warn\nrtspAddress: :8554\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\npaths:\n  all_others:\n' > "$PRIV/mediamtx.yml"
# In private/: mediamtx writes a self-signed certificate and key where it runs.
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
ffmpeg -loglevel error -re -f lavfi -i testsrc2=size=896x512:rate=10 -c:v libx264 -preset ultrafast \
  -tune zerolatency -g 10 -pix_fmt yuv420p -f rtsp rtsp://127.0.0.1:8554/garden > "$PRIV/ffmpeg.log" 2>&1 &
pids+=($!)

# The helper (rendezvous + relay), for away access.
(cd "$ROOT/cloud" && PORT=$HELPER DATA_DIR="$PRIV/helper" cargo run -q -p camstead-selfhost) > "$PRIV/helper.log" 2>&1 &
pids+=($!)
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --example remote_probe) || exit 1
for _ in $(seq 1 240); do curl -s -o /dev/null "http://127.0.0.1:$HELPER/health" && break; sleep 0.5; done

# Host port → the phone's home-network address (10.0.2.15), not loopback.
adb -s "$DEVICE" emu redir del tcp:$FWD >/dev/null 2>&1
adb -s "$DEVICE" emu redir add tcp:$FWD:47443 >/dev/null || exit 1

DEFINES=(--dart-define=RTSP_URL=rtsp://10.0.2.2:8554/garden
  --dart-define=RENDEZVOUS_URL=http://10.0.2.2:$HELPER
  --dart-define=DEV_MENU=true --dart-define=DEMO_LIVE_EVENTS=false)
cd "$ROOT/app" || exit 1
# --no-uninstall: `flutter test` removes the app afterwards by default, and
# with it the hub this journey set up.
tool/capture_shots.sh "$DEVICE" "$OUT" integration_test/use_as_hub_test.dart "${DEFINES[@]}" \
  --no-uninstall > "$OUT/journey.log" 2>&1 &
journey=$!
until grep -q 'CAMSTEAD_RESULT HUB_QA_READY' "$OUT/journey.log"; do
  kill -0 $journey 2>/dev/null || { say "the journey ended early (journey.log)"; exit 1; }
  sleep 1
done

# 1. The home-network address.
id=$(hub_id)
[ -n "$id" ] && say "1. home network: the hub answers on the phone's own address" || say "1. FAILED: no answer on the phone's address"

# 2. Another phone: pairs there, then reaches it through the helper only.
link=$(adb -s "$DEVICE" shell run-as com.mycamstead.app cat files/qa_invite | tr -d '\r')
link=$(printf '%s' "$link" | sed -E "s/([?&])a=[^&]*/\1a=127.0.0.1:$FWD/")
# Its WebRTC candidate is on this machine's LAN address: from the emulator,
# 127.0.0.1 is the phone itself.
lan=$(ip -4 route get 1.1.1.1 | sed -nE 's/.* src ([0-9.]+).*/\1/p')
PROBE_IP=$lan "$ROOT/hub/target/debug/examples/remote_probe" "$link" "http://127.0.0.1:$HELPER" > "$OUT/probe.log" 2>&1
grep -q 'paired as' "$OUT/probe.log" && grep -q '^answer via rendezvous' "$OUT/probe.log" &&
  grep -q "^data channel 'api' open" "$OUT/probe.log" && ! grep -q '^Error' "$OUT/probe.log" &&
  say "2. another phone paired on the home network and reached the hub through the helper" ||
  say "2. FAILED: see probe.log"

# 3. The app in the background.
adb -s "$DEVICE" shell input keyevent KEYCODE_HOME
sleep 20
[ "$(hub_id)" = "$id" ] && say "3. background: the hub still answers after 20 s" || say "3. FAILED: no answer in the background"
adb -s "$DEVICE" shell cmd statusbar expand-notifications
sleep 2
adb -s "$DEVICE" exec-out screencap -p > "$OUT/hub_07_notification.png"
adb -s "$DEVICE" shell cmd statusbar collapse
adb -s "$DEVICE" shell am start -n com.mycamstead.app/.MainActivity >/dev/null
wait $journey
code=$?
say "journey exit=$code"

# The journey's build runs the journey when opened, so the normal build
# goes over it, keeping its data, and the owner opens it once. (`flutter
# test` force-stopped the app, and Android sends a stopped app no boot or
# update broadcast until it's opened.)
fvm flutter build apk --debug "${DEFINES[@]}" > "$OUT/build.log" 2>&1 || { say "FAILED: build"; exit 1; }
adb -s "$DEVICE" install -r build/app/outputs/flutter-apk/app-debug.apk > /dev/null
sleep 3
adb -s "$DEVICE" shell am start -W -n com.mycamstead.app/.MainActivity | grep -E 'Status|Error' |
  sed 's/^/   opened: /' | tee -a "$OUT/results.txt"
up=
for _ in $(seq 1 60); do [ "$(hub_id)" = "$id" ] && { up=1; break; }; sleep 1; done
[ -n "$up" ] && say "   the app runs the same hub" || say "   the app didn't bring the hub up"
adb -s "$DEVICE" shell input keyevent KEYCODE_HOME
sleep 3
adb -s "$DEVICE" shell dumpsys package com.mycamstead.app | grep -m1 -o 'stopped=[a-z]*' |
  sed 's/^/   before the reboot: /' | tee -a "$OUT/results.txt"

# 4. A reboot: back without opening the app. As from the power menu: `adb
# reboot` skips Android's shutdown, which may lose the app's just-cleared
# "stopped" state, and a stopped app gets no boot broadcast.
adb -s "$DEVICE" shell svc power reboot userrequested
sleep 5
adb -s "$DEVICE" wait-for-device
for _ in $(seq 1 120); do
  [ "$(adb -s "$DEVICE" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ] && break
  sleep 2
done
booted=$(date +%s)
back=
for _ in $(seq 1 120); do
  [ "$(hub_id)" = "$id" ] && { back=$(( $(date +%s) - booted )); break; }
  sleep 1
done
[ -n "$back" ] && say "4. after a reboot: the same hub answers ${back} s after boot, the app never opened" ||
  say "4. FAILED: no answer after the reboot"
adb -s "$DEVICE" shell dumpsys activity services com.mycamstead.app/.hub.HubService |
  grep -m1 -o 'isForeground=[a-z]*' | sed 's/^/   service: /' | tee -a "$OUT/results.txt"
adb -s "$DEVICE" shell cmd statusbar expand-notifications
sleep 2
adb -s "$DEVICE" exec-out screencap -p > "$OUT/hub_08_after_reboot.png"
adb -s "$DEVICE" shell cmd statusbar collapse

# 5. An update (the same build again): back on its own, the app not opened.
updated=$(date +%s)
adb -s "$DEVICE" install -r build/app/outputs/flutter-apk/app-debug.apk > /dev/null
back=
for _ in $(seq 1 60); do
  [ "$(hub_id)" = "$id" ] && { back=$(( $(date +%s) - updated )); break; }
  sleep 1
done
[ -n "$back" ] && say "5. after an update: the same hub answers ${back} s after the install, the app not opened" ||
  say "5. FAILED: no answer after the update"
exit $code
