#!/usr/bin/env bash
# The Linux desktop app adds a real Tapo like a user (README here), against
# the hub tapo_hub_qa.sh started (with no camera on it: `stop` it first, or
# DELETE the camera). A second `camstead-hub pair` link for the app; the
# app asks to join, the owner (curl) approves it as an admin, then
# integration_test/tapo_desktop_test.dart: Add camera, the Tapo discovery
# found, one wrong password, the Camera Account, live view. Screenshots
# and results go to private/desktop (they show the camera's picture). From the
# repository root, holding the camera's lock (no password on a command
# line: the journey reads ~/.config/camstead/tapo.env itself):
#   app/tool/lock.sh tapo docs/qa/2026-12-04-v1/tapo/desktop.sh
# HOST: the camera's address. PORT: the hub's (18643).
set -uo pipefail
ROOT=$(git rev-parse --show-toplevel)
HERE=$ROOT/docs/qa/2026-12-04-v1/tapo
P=$HERE/private/hub-run
OUT=$HERE/private/desktop
HOST=${HOST:?set HOST to the camera address}
PORT=${PORT:-18643}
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
(cd "$ROOT/app" && rm -rf build/qa-tapo-home &&
  FVM_CACHE_PATH=${FVM_CACHE_PATH:-$HOME/fvm} SHOT_HOME=build/qa-tapo-home nix develop ..#desktop -c "$ROOT/docs/qa/2026-10-26-desktop-clients/linux/shots.sh" "$OUT" \
    integration_test/tapo_desktop_test.dart --dart-define=PAIR_URI="$PAIR" --dart-define=CAM_HOST="$HOST" \
    --dart-define-from-file="$HOME/.config/camstead/tapo.env") 2>&1 | grep --line-buffered -v 'Git tree' > "$log"
code=${PIPESTATUS[0]}
say "journey exit $code; $(grep -c 'All tests passed' "$log") passed"
sed -E 's/192\.168\.[0-9]+\.[0-9]+/<lan>/g' "$OUT/results.txt" | tee -a "$OUT/qa.txt"
exit "$code"
