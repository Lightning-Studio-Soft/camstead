#!/usr/bin/env bash
# Live video and PTZ reliability on a real iPhone against the real
# camera (README.md here). Run from hub/ with the hub already running
# (`--dev-http 127.0.0.1:8181`, and `--cloud-url` when the phone can't reach
# the hub's LAN port):
#
#   ../docs/qa/2026-10-10-live-reliability/live_qa.sh <out dir> [soak seconds]
#
# A hub that already has an owner: TOKEN=<an owner's or admin's device
# token> (HUB_API, default https://127.0.0.1:8443) pairs the phone as a member.
#
# The Mac (MAC=user@mac-host, required) has the app in ~/dev/camstead/app
# and the iPhone (UDID) on USB. Signing uses the review keychain there,
# unlocked for this run only (KC). Never the siren.
set -euo pipefail
OUT=${1:?out dir}; SOAK=${2:-120}
MAC=${MAC:?set MAC=user@mac-host}
UDID=${UDID:?the iPhone UDID, from xcrun devicectl list devices}
CAM=${CAM:-01a108b9-d043-728a-999a-bf36943c7418}
# The Mac's signing keychain folder (review.keychain-db and its keychain-password).
KC=${KC:?set KC to the signing keychain folder on the Mac}
mkdir -p "$OUT"
HUB=${HUB:-./target/release/camstead-hub}
START=$(date -u +%Y-%m-%dT%H:%M:%S)

# A console code pairs only the hub's first device: on a hub that has an
# owner, TOKEN (an owner's or admin's device token) makes the phone a member
# link (POST /v1/pairing-codes; it names the running hub's helper itself).
# Otherwise the running hub's helper must be in the link too (CLOUD_URL),
# for a phone that can't reach the LAN port.
if [ -n "${TOKEN:-}" ]; then
  PAIR=$(curl -sk -X POST "${HUB_API:-https://127.0.0.1:8443}/v1/pairing-codes" -H "Authorization: Bearer $TOKEN" |
    grep -o 'camstead://pair[^"]*' | head -1)
else
  PAIR=$("$HUB" --data-dir .data ${CLOUD_URL:+--cloud-url "$CLOUD_URL"} pair 2>/dev/null | grep -o 'camstead://pair[^ ]*' | head -1)
fi
[ -n "$PAIR" ] || { echo "no pairing link"; exit 1; }

# The camera's motor positions, every 0.4 s: "epoch_ms pan tilt".
( while :; do
    p=$(curl -s -m2 "http://127.0.0.1:8181/dev/cameras/$CAM/ptz" || true)
    printf '%s %s\n' "$(date +%s%3N)" "$(printf '%s' "$p" | sed 's/{"pan":\([-0-9]*\),"tilt":\([-0-9]*\)}/\1 \2/')"
    sleep 0.4
  done ) > "$OUT/positions.log" &
POLL=$!
# The camera's round trip from the Mac, twice a second, with times: a camera
# that chokes shows it here first.
ssh -o BatchMode=yes "$MAC" "ping --apple-time -i 0.5 ${CAM_HOST:?pass the camera address}" > "$OUT/camera_ping.log" 2>&1 &
PING=$!
trap 'kill $POLL $PING 2>/dev/null || true; ssh -o BatchMode=yes "$MAC" "pkill -f \"ping --apple-time\"" || true; ssh -o BatchMode=yes "$MAC" "security lock-keychain $KC/review.keychain-db" || true' EXIT

# A phone on Wi-Fi only (no USB): `flutter test` can't start the app there,
# `flutter drive` can (it publishes the VM service port).
if [ -n "${WIRELESS:-}" ]; then
  RUN="drive --driver=test_driver/integration_test.dart --target=integration_test/live_reliability_test.dart --publish-port"
else
  RUN="test integration_test/live_reliability_test.dart"
fi
# One SSH session: macOS keeps the unlock to the session that made it.
ssh -o BatchMode=yes "$MAC" "security unlock-keychain -p \"\$(cat $KC/keychain-password)\" $KC/review.keychain-db && cd ~/dev/camstead/app && export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer LANG=en_US.UTF-8 PATH=/opt/homebrew/bin:\$PATH && \
  ~/fvm/versions/3.47.5/bin/flutter $RUN -d $UDID \
  --dart-define=PAIR_URI='$PAIR' --dart-define=SOAK_SECONDS=$SOAK --dart-define=HD_ROUNDS=${HD_ROUNDS:-0} 2>&1" > "$OUT/phone.log" || echo "flutter $RUN exited $?"

# Flutter can install a stale app from build/ios and report a pass for
# whatever test that app holds: no result lines means this journey never ran.
if ! grep -q 'CAMSTEAD_RESULT' "$OUT/phone.log"; then
  echo "the journey didn't run (no CAMSTEAD_RESULT lines in $OUT/phone.log)"
  exit 1
fi
grep -h 'CAMSTEAD_RESULT' "$OUT/phone.log" | sed 's/.*CAMSTEAD_RESULT //' | tee "$OUT/results.txt"
grep -h 'CAMSTEAD_STATS' "$OUT/phone.log" | sed 's/.*CAMSTEAD_STATS //' > "$OUT/stats.jsonl" || true

# PTZ: the camera must be still within 1.5 s of every release.
grep -h 'CAMSTEAD_PTZ' "$OUT/phone.log" | sed 's/.*CAMSTEAD_PTZ //' > "$OUT/ptz_marks.txt" || true
awk -v marks="$OUT/ptz_marks.txt" -f "$(dirname "$0")/ptz_check.awk" "$OUT/positions.log" | tee -a "$OUT/results.txt"

# The hub's side (HUB_LOG = the running hub's log, with camstead_hub and
# camstead_media at debug): stops that took 1 s or more or failed, and gaps
# of 2 s or more in the camera's streams. A frozen camera answers no
# position reads, so the check above can only say "not measured" then.
if [ -n "${HUB_LOG:-}" ]; then
  sed 's/\x1b\[[0-9;]*m//g' "$HUB_LOG" | awk -v from="$START" '$1 >= from' \
    | grep -E 'ptz stop camera=.*ms=([0-9]{4,}|[0-9]+ ok=false)|ptz stop failed|max_gap_ms=([2-9][0-9]{3}|[0-9]{5,})|no frames for' \
    | sed 's/^\([0-9T:-]*\)\.[0-9]*Z */\1 /' | tee "$OUT/hub_findings.txt" | tee -a "$OUT/results.txt" || true
  echo "hub: $(grep -c 'ptz stop camera' "$OUT/hub_findings.txt" || true) slow or failed stops, $(grep -cE 'max_gap_ms|no frames' "$OUT/hub_findings.txt" || true) stream gaps of 2 s or more" | tee -a "$OUT/results.txt"
fi
