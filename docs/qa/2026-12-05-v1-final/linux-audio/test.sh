#!/usr/bin/env bash
# One integration test of the Linux app, headless (README here), with no
# sound server (NO_SOUND=1, the default here) or with one (NO_SOUND=):
#   test.sh <log> <test file> [flutter test args…]
# SOUND/CHECK defines for no_sound_test.dart follow NO_SOUND.
# From anywhere; it runs `nix develop .#desktop` itself.
set -uo pipefail
log=${1:?log}; test=${2:?test file}; shift 2
ROOT=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
mkdir -p "$(dirname "$log")"; log=$(cd "$(dirname "$log")" && pwd)/$(basename "$log")
# APP_HOME keeps one home across runs (a restart); else a fresh one.
home=${APP_HOME:-$(dirname "$log")/home-$(basename "$log" .log)}
[ -n "${APP_HOME:-}" ] || rm -rf "$home"
cd "$ROOT/app" || exit 1
env -u PULSE_SERVER NO_SOUND=${NO_SOUND-1} FVM_CACHE_PATH=${FVM_CACHE_PATH:-$HOME/fvm} \
  nix develop "$ROOT#desktop" -c "$ROOT/docs/qa/2026-10-26-desktop-clients/linux/headless.sh" "$home" \
  fvm flutter test "integration_test/$test" -d linux --dart-define-from-file=env/local.json \
    --dart-define=SOUND=$([ -n "${NO_SOUND-1}" ] && echo false || echo true) "$@" > "$log" 2>&1
s=$?
echo "EXIT $s" >> "$log"
exit $s
