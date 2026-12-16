#!/usr/bin/env bash
# Inside headless.sh's session, from app/ (journey.sh runs it): a
# StatusNotifierWatcher on the session's bus (the desktop's tray: touching
# <private>/click-open clicks its Open), then one integration test on
# Linux, keeping its CAMSTEAD_RESULT lines.
#   run_test.sh <out dir> <private dir> <test file> <flutter test args…>
set -uo pipefail
hubqa=$(git rev-parse --show-toplevel)/docs/qa/2026-10-26-desktop-hub/linux
out=$1 priv=$2 test=$3
shift 3
rm -f "$priv/click-open"
fvm dart --packages=.dart_tool/package_config.json "$hubqa/sni_watcher.dart" "$priv/click-open" "Open Camstead" > "$priv/sni.log" 2>&1 &
watcher=$!
for _ in $(seq 1 100); do grep -q 'SNI watcher' "$priv/sni.log" 2>/dev/null && break; sleep 0.2; done
fvm flutter test "integration_test/$test" -d linux --dart-define-from-file=env/local.json \
  --dart-define=SHOT_DIR="$out/shots" "$@" 2>&1 |
  while IFS= read -r line; do
    printf '%s\n' "$line"
    case "$line" in *CAMSTEAD_RESULT*) printf '%s\n' "${line##*CAMSTEAD_RESULT }" >> "$out/results.txt" ;; esac
  done
status=${PIPESTATUS[0]}
kill "$watcher" 2>/dev/null
exit "$status"
