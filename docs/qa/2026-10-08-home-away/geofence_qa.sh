#!/usr/bin/env bash
# Background geofencing against a real hub: runs
# app/integration_test/geofence_real_hub_test.dart and, when it asks, grants
# location and moves the emulator out of the geofence and back.
#
#   cd app && nix develop .. -c ../docs/qa/2026-10-08-home-away/geofence_qa.sh emulator-5584 env/geofence-qa.json
#
# env/geofence-qa.json (gitignored) holds PAIR_URI (a fresh `make pair` link),
# HUB_HOST=10.0.2.2 and, for the rendezvous round, RENDEZVOUS_URL. `make pair`
# pairs only a hub's first device: on a hub that has an owner, PAIR_URI is an
# invite (`POST /v1/pairing-codes` with the owner's token).
# The places are public: Praça do Comércio, Lisbon, and a point ~1.5 km north.
set -euo pipefail
dev=$1
env_file=$2
log=${LOG:-$(mktemp)}
home="-9.1364 38.7075"  # adb order: longitude latitude
away="-9.1390 38.7210"
fix() { adb -s "$dev" emu geo fix $1 >/dev/null; }

fix "$home"
(fvm flutter test integration_test/geofence_real_hub_test.dart -d "$dev" \
  --dart-define-from-file="$env_file" >"$log" 2>&1; echo "EXIT $?" >>"$log") &
target=$home
while ! grep -q '^EXIT' "$log"; do
  step=$(grep -o 'CAMSTEAD_STEP .*' "$log" | tail -1 | cut -d' ' -f2- || true)
  case "$step" in
    grant)
      adb -s "$dev" shell pm grant com.mycamstead.app android.permission.ACCESS_FINE_LOCATION || true
      adb -s "$dev" shell pm grant com.mycamstead.app android.permission.ACCESS_BACKGROUND_LOCATION || true
      ;;
    *away) target=$away ;;
    *home) target=$home ;;
  esac
  # A fix every few seconds keeps the fused location provider moving.
  fix "$target"
  sleep 3
done
grep -E 'CAMSTEAD_RESULT|All tests passed|Some tests failed|^EXIT' "$log"
