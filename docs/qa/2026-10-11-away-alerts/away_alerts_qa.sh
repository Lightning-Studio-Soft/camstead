#!/usr/bin/env bash
# "Away alerts" (ADR 0018) end to end, from the repo root in `nix develop`,
# with the hub library built (`make -C app native`); README here:
#   docs/qa/2026-10-11-away-alerts/away_alerts_qa.sh <emulator serial> <out dir> <cloud URL>
# The emulator (Google APIs image, so FCM) runs "Phone only" with the
# owner's camera (its login, CAM_USER and CAM_PASS, from
# ~/.config/camstead/cam.env on the host, through host-exec; the password
# never printed), Away alerts on, then Away mode. When the
# journey is ready, this posts a person alert to the camera's channel as the
# camera would (its own test reached the cloud when it was armed), and the
# phone must show it. The camera's webhook slots are listed before and after.
set -uo pipefail
DEVICE=${1:?emulator serial}
OUT=${2:?out dir}
CLOUD=${3:?cloud URL, e.g. the dev stack ApiUrl}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-11-away-alerts/private
CAMERA=${CAM_HOST:?pass the camera address}
mkdir -p "$OUT" "$PRIV"
OUT=$(cd "$OUT" && pwd)
# capture_shots.sh writes the journey's lines to results.txt; ours go here.
: > "$OUT/qa.txt"
say() { printf '%s\n' "$*" | tee -a "$OUT/qa.txt"; }
cam_pass() { sh -c '. ~/.config/camstead/cam.env && printf %s "$CAM_PASS"'; }
cam_user() { sh -c '. ~/.config/camstead/cam.env && printf %s "${CAM_USER:-admin}"'; }
slots() {
  CAM_USER="$(cam_user)" CAM_PASS="$(cam_pass)" "$ROOT/hub/target/debug/examples/webhook_probe" "$CAMERA" list
}

(cd "$ROOT/hub" && cargo build -q -p camstead-reolink --example webhook_probe) || exit 1
say "camera webhook slots before:"; slots | sed 's/^/   /' | tee -a "$OUT/qa.txt"

cd "$ROOT/app" || exit 1
tool/capture_shots.sh "$DEVICE" "$OUT" integration_test/away_alerts_test.dart \
  --dart-define=ENABLE_PUSH=true --dart-define=RENDEZVOUS_URL="$CLOUD" \
  --dart-define=DEV_MENU=true --dart-define=DEMO_LIVE_EVENTS=false \
  --dart-define=CAM_HOST="$CAMERA" --dart-define=CAM_USER="$(cam_user)" --dart-define=CAM_PASS="$(cam_pass)" \
  --no-uninstall > "$OUT/journey.log" 2>&1 &
journey=$!
# The phone hub's log, for when something fails (it can name cameras).
hub_log() {
  adb -s "$DEVICE" exec-out run-as com.mycamstead.app cat files/phone-hub.log > "$PRIV/hub.log" 2>/dev/null
}
until grep -q 'CAMSTEAD_RESULT ALERTS_READY' "$OUT/journey.log"; do
  kill -0 $journey 2>/dev/null || { hub_log; say "the journey ended early (journey.log; the hub's log in private/)"; exit 1; }
  sleep 1
done
say "armed: slots now:"; slots | sed 's/^/   /' | tee -a "$OUT/qa.txt"

# The camera's channel, from the phone hub's own database (the app's data;
# the address is a secret, never printed).
rm -f "$PRIV"/hub.db*
for f in hub.db hub.db-wal hub.db-shm; do
  adb -s "$DEVICE" exec-out run-as com.mycamstead.app cat "files/phone-hub/$f" > "$PRIV/$f" 2>/dev/null
done
url=$(nix shell nixpkgs#sqlite -c sqlite3 "$PRIV/hub.db" "select value from meta where key = 'cloud_alerts'" |
  sed -n 's/.*"url":"\([^"]*\)".*/\1/p' | head -1)
rm -f "$PRIV"/hub.db*
[ -n "$url" ] || { say "no channel address in the hub"; exit 1; }
# What the E1 Pro posts, as a person alert (contracts/alerts.md).
body=$(sed 's/"type":"TEST"/"type":"PEOPLE"/' "$ROOT/contracts/fixtures/alerts/reolink_test.json")
answer=$(curl -s -X POST "$url" -H 'content-type: application/json' --data-binary "$body")
say "the cloud answered the alert: $answer"

wait $journey
code=$?
hub_log
say "journey exit=$code"
say "camera webhook slots after:"; slots | sed 's/^/   /' | tee -a "$OUT/qa.txt"
exit $code
