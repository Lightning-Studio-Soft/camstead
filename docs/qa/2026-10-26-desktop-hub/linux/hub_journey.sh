#!/usr/bin/env bash
# Inside headless.sh's session (as_hub.sh runs it from app/): a
# StatusNotifierWatcher on this session's bus (sni_watcher.dart, the
# desktop's side of a tray), then the journey that makes this computer the
# hub (integration_test/desktop_as_hub_test.dart), saving the X screen at
# each CAMSTEAD_SHOT and its CAMSTEAD_RESULT lines.
#   hub_journey.sh <out dir> <private dir> <flutter test args…>
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
out=$1
priv=$2
shift 2
fvm dart --packages=.dart_tool/package_config.json "$here/sni_watcher.dart" "$priv/click-open" "Open Camstead" > "$priv/sni.log" 2>&1 &
watcher=$!
# The watcher owns its name before the app's tray looks for one.
for _ in $(seq 1 100); do grep -q 'SNI watcher' "$priv/sni.log" 2>/dev/null && break; sleep 0.2; done
fvm flutter test integration_test/desktop_as_hub_test.dart -d linux \
  --dart-define-from-file=env/local.json "$@" 2>&1 |
  while IFS= read -r line; do
    printf '%s\n' "$line"
    case "$line" in
      *CAMSTEAD_SHOT*)
        name="${line##*CAMSTEAD_SHOT }"
        name="${name//[^A-Za-z0-9_.-]/}"
        import -window root "$out/$name.png" < /dev/null
        ;;
      *CAMSTEAD_RESULT*) printf '%s\n' "${line##*CAMSTEAD_RESULT }" >> "$out/results.txt" ;;
    esac
  done
status=${PIPESTATUS[0]}
kill "$watcher" 2>/dev/null
exit "$status"
