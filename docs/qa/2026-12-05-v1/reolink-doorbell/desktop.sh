#!/usr/bin/env bash
# The owner's Reolink doorbell in the Linux desktop app (README here), on the
# hub doorbell_hub_qa.sh started, with the doorbell already added through
# the hub's API (the app's Add camera would first try Reolink's factory
# login, admin with no password, which this doorbell must never get). A
# second `camstead-hub pair` link for the app; the app asks to join, the
# owner (curl) approves it as an admin, then
# integration_test/doorbell_desktop_test.dart: the list, Add camera's
# discovery, live view and its controls, the settings, the sounds; it only
# looks. Screenshots and results go to private/desktop (they show a real
# home). No login reaches the app. From the repository root:
#   app/tool/lock.sh doorbell docs/qa/2026-12-05-v1/reolink-doorbell/desktop.sh
# HOST: the doorbell's address. PORT: the hub's (18743). CHANGE_TUNE=true (the
# owner's yes, each time): the visitor tune to Piano key and back, in the app.
set -uo pipefail
ROOT=$(git rev-parse --show-toplevel)
HERE=$ROOT/docs/qa/2026-12-05-v1/reolink-doorbell
P=$HERE/private/hub-run
OUT=$HERE/private/desktop
HOST=${HOST:?set HOST to the camera address}
PORT=${PORT:-18743}
API=https://127.0.0.1:$PORT
HUB=${HUB_BIN:?the running hub binary}
owner=$(cat "$P/owner")
mkdir -p "$OUT"
: > "$OUT/qa.txt"
say() { printf '%s %s\n' "$(date -u +%T)" "$*" | sed -E 's/192\.168\.[0-9]+\.[0-9]+/<lan>/g' | tee -a "$OUT/qa.txt"; }
as_owner() { curl -ksS -H "Authorization: Bearer $owner" -H 'content-type: application/json' "$@"; }
PAIR=$("$HUB" --data-dir "$P/data" --port "$PORT" --no-cloud pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
[ -n "$PAIR" ] || { say "no pairing link"; exit 1; }
log=$OUT/journey.log
: > "$log"
(
  tail -n +1 -F "$log" 2>/dev/null | while IFS= read -r line; do
    case "$line" in
      *"CAMSTEAD_STEP waiting"*)
        sleep 3
        id=$(as_owner "$API/v1/pair/requests" | grep -o '"id":"[^"]*"' | head -1 | cut -d'"' -f4)
        say "the app's request approved as an admin: HTTP $(as_owner -o /dev/null -w '%{http_code}' -X POST "$API/v1/pair/requests/$id/approve" --data '{"role":"admin"}')"
        break
        ;;
    esac
  done
) < /dev/null &
answerer=$!
trap 'kill $answerer 2>/dev/null' EXIT
(cd "$ROOT/app" && rm -rf build/qa-doorbell-home &&
  FVM_CACHE_PATH=${FVM_CACHE_PATH:-$HOME/fvm} SHOT_HOME=build/qa-doorbell-home nix develop ..#desktop -c "$ROOT/docs/qa/2026-10-26-desktop-clients/linux/shots.sh" "$OUT" \
    integration_test/doorbell_desktop_test.dart --dart-define=PAIR_URI="$PAIR" --dart-define=CAM_HOST="$HOST" --dart-define=CHANGE_TUNE="${CHANGE_TUNE:-false}") 2>&1 | grep --line-buffered -v 'Git tree' > "$log"
code=${PIPESTATUS[0]}
say "journey exit $code; $(grep -c 'All tests passed' "$log") passed"
sed -E 's/192\.168\.[0-9]+\.[0-9]+/<lan>/g' "$OUT/results.txt" | tee -a "$OUT/qa.txt"
exit "$code"
