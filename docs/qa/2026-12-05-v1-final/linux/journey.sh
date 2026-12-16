#!/usr/bin/env bash
# The v1 Linux journeys (README here), headless, test patterns only:
#  1. the test-pattern camera (pattern_camera.sh) on 127.0.0.1;
#  2. run 1, integration_test/desktop_journey_test.dart (the macOS run's,
#     v1/mac) with KEEP_CAMERA=true: Welcome → This computer, Add camera,
#     live Standard and HD, PTZ, a recording played, History, Home/Away, a
#     dark theme, Pair a phone (phone.py from ../mac plays a phone on this
#     machine's LAN address: asks, is approved, lists the cameras, takes a
#     snapshot with its own token), then the window closed: the script
#     checks the app and its hub still run and clicks the tray's Open;
#  3. run 2, the app started again with the same home (a restart):
#     integration_test/desktop_journeys_test.dart with RESTARTED=true
#     REMOVE=true: the hub and camera back, live, HD, joystick, a saved
#     preset, a recording, the camera's recordings, History's clip,
#     Away/Home, three themes, an invite link, Notifications, the camera
#     removed.
# In `nix develop .#rust` from the repository root, after `cargo build -p
# camstead-onvif --example fake_onvif_camera` and `make native`-style
# `app/tool/build_native.sh linux`:
#   docs/qa/2026-12-05-v1-final/linux/journey.sh <out dir> [run1|run2|both]
# The desktop hub uses 8443 and UDP 8555: nothing else may hold them.
set -uo pipefail
OUT=${1:?out dir}; WHICH=${2:-both}
ROOT=$(git rev-parse --show-toplevel)
HERE=$ROOT/docs/qa/2026-12-05-v1-final/linux
CLIENTS=$ROOT/docs/qa/2026-10-26-desktop-clients/linux
PRIV=$HERE/private/journey
export FVM_CACHE_PATH=${FVM_CACHE_PATH:-$HOME/fvm}
mkdir -p "$PRIV" "$OUT/run1" "$OUT/run2"
OUT=$(cd "$OUT" && pwd)
[ "$WHICH" != run2 ] && rm -rf "$PRIV/home" "$PRIV/phone"
mkdir -p "$PRIV/phone"
groups=()
cleanup() {
  for g in "${groups[@]}"; do kill -- "-$g" 2>/dev/null; done
  "$HERE/pattern_camera.sh" "$PRIV/pattern" stop
}
trap cleanup EXIT
say() { printf '%s\n' "$*" | sed "s|$ROOT|<repo>|g; s|$HOME|~|g" | tee -a "$OUT/qa.txt"; }
fail() { say "FAIL: $*"; exit 1; }
wait_for() { # <file> <pattern> <seconds> [pid that must live]
  local end=$((SECONDS + $3))
  while [ $SECONDS -lt "$end" ]; do
    grep -q "$2" "$1" 2>/dev/null && return 0
    [ -n "${4:-}" ] && ! kill -0 "$4" 2>/dev/null && return 1
    sleep 1
  done
  return 1
}
curl -sk -o /dev/null --max-time 2 https://127.0.0.1:8443/v1/hub && fail "something answers on 8443 already"
CAM=$("$HERE/pattern_camera.sh" "$PRIV/pattern" start) || fail "the pattern camera didn't start"
say "$(date -Is) pattern camera at $CAM; disk: $(df -h --output=avail "$PRIV" | tail -1) free"
LAN=$(ip -4 route get 1.1.1.1 | grep -o 'src [0-9.]*' | cut -d' ' -f2)

app() { # <run> <test> <args…>: the app in its headless session, in the background
  local run=$1 test=$2; shift 2
  : > "$OUT/$run/results.txt"
  (cd "$ROOT/app" && exec setsid nix develop "$ROOT#desktop" -c "$CLIENTS/headless.sh" "$PRIV/home" \
    bash "$HERE/run_test.sh" "$OUT/$run" "$PRIV" "$test" --dart-define=CAMERA_HOST="$CAM" "$@") \
    > "$PRIV/$run.log" 2>&1 &
  APP=$!
  groups+=("$APP")
}

if [ "$WHICH" != run2 ]; then
  app run1 desktop_journey_test.dart --dart-define=LINK_FILE="$PRIV/link" --dart-define=KEEP_CAMERA=true
  wait_for "$PRIV/run1.log" 'CAMSTEAD_STEP link written' 1500 "$APP" || fail "run 1 wrote no link (private/journey/run1.log)"
  say "run 1: $(grep -o 'the hub after.*' "$OUT/run1/results.txt" | head -1)"
  nix shell nixpkgs#python3 -c python3 -I "$ROOT/docs/qa/2026-12-04-v1/mac/phone.py" "$PRIV/link" "$PRIV/phone" 300 2>&1 | tee -a "$OUT/qa.txt"
  wait_for "$PRIV/run1.log" 'CAMSTEAD_STEP hidden' 600 "$APP" || fail "run 1 didn't close its window"
  sleep 2
  say "window closed: app runs $(kill -0 "$APP" 2>/dev/null && echo yes || echo no), its hub on $LAN:8443 HTTP $(curl -sk -o /dev/null -w '%{http_code}' --max-time 5 "https://$LAN:8443/v1/hub")"
  touch "$PRIV/click-open"
  wait "$APP"; s1=$?
  say "tray: $(grep '^SNI clicked' "$PRIV/sni.log")"
  say "run 1: exit $s1, $(grep -E 'All tests passed|Some tests failed' "$PRIV/run1.log" | tail -1)"
  sed 's/^/   /' "$OUT/run1/results.txt" | tee -a "$OUT/qa.txt"
fi
if [ "$WHICH" != run1 ]; then
  say "$(date -Is) run 2: the app started again (same home)"
  app run2 desktop_journeys_test.dart --dart-define=RESTARTED=true --dart-define=REMOVE=true
  wait "$APP"; s2=$?
  say "run 2: exit $s2, $(grep -E 'All tests passed|Some tests failed' "$PRIV/run2.log" | tail -1)"
  sed 's/^/   /' "$OUT/run2/results.txt" | tee -a "$OUT/qa.txt"
fi
exit $(( ${s1:-0} + ${s2:-0} ))
