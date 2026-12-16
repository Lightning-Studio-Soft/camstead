#!/usr/bin/env bash
# Access requests end to end (ADR 0107): a hub of its own on its own ports,
# with an owner paired by curl; the app on DEVICE scans the hub's console
# code (`camstead-hub pair`) and waits. The owner, with curl, denies the
# first request and approves the second as a viewer
# (app/integration_test/pair_request_test.dart says when it waits).
#
#   cd app && ../docs/qa/2026-10-26-pair-requests/pair_request_qa.sh <device> <out dir>
#
# Inside the root's `nix develop`. HUB (default ../hub/target/debug/camstead-hub,
# `cargo build -p camstead-hub` first); PORT (18643), UDP (18655).
set -euo pipefail
device=$1
out=$(realpath -m "$2")
HUB=${HUB:-../hub/target/debug/camstead-hub}
PORT=${PORT:-18643}
UDP=${UDP:-18655}
mkdir -p "$out" build
data=$(mktemp -d -p "$PWD/build" pairqa.XXXXXX)
api="https://127.0.0.1:$PORT"
log="$out/journey.log"
: >"$log"

"$HUB" --data-dir "$data" --port "$PORT" --udp-port "$UDP" --no-cloud run >"$out/hub.log" 2>&1 &
hub=$!
cleanup() {
  kill "$hub" 2>/dev/null || true
  [ -n "${answerer:-}" ] && kill "$answerer" 2>/dev/null || true
  rm -rf "$data"
}
trap cleanup EXIT
for _ in $(seq 1 120); do
  curl -sk "$api/v1/hub" >/dev/null && break
  sleep 0.5
done

link() { "$HUB" --data-dir "$data" --port "$PORT" --no-cloud pair | grep -o 'camstead://pair[^ ]*' | head -1; }
code_of() { printf '%s' "$1" | sed 's/.*[?&]c=\([^&]*\).*/\1/'; }

# The owner: the hub's first device (a console code, as today).
owner=$(curl -sk "$api/v1/pair" -H 'content-type: application/json' \
  --data "{\"code\":\"$(code_of "$(link)")\",\"deviceName\":\"Owner (curl)\",\"platform\":\"desktop\"}" |
  sed -n 's/.*"token":"\([^"]*\)".*/\1/p')
[ -n "$owner" ] || { echo "owner pairing failed"; exit 1; }
as_owner() { curl -sk -H "authorization: Bearer $owner" -H 'content-type: application/json' "$@"; }

# An older app with the same console code: refused, nobody comes in.
old=$(curl -sk -o /dev/null -w '%{http_code}' "$api/v1/pair" -H 'content-type: application/json' \
  --data "{\"code\":\"$(code_of "$(link)")\",\"deviceName\":\"Old app\",\"platform\":\"android\"}")
echo "old app with a console code: $old" | tee "$out/curl.txt"

# The phone's link: a console code, as the first-run QR or `make pair` show.
PAIR=$(link)

pending() { as_owner "$api/v1/pair/requests" | grep -o '"id":"[^"]*"' | head -1 | cut -d'"' -f4; }

# The owner answers when the journey says it waits.
(
  tail -n +1 -F "$log" 2>/dev/null | while IFS= read -r line; do
    case "$line" in
      *"CAMSTEAD_STEP waiting 1"*)
        sleep 5
        id=$(pending)
        as_owner "$api/v1/pair/requests" >"$out/requests_1.json"
        code=$(as_owner -o /dev/null -w '%{http_code}' -X POST "$api/v1/pair/requests/$id/deny")
        again=$(as_owner -o /dev/null -w '%{http_code}' -X POST "$api/v1/pair/requests/$id/deny")
        echo "deny $id: $code; again: $again" | tee -a "$out/curl.txt"
        ;;
      *"CAMSTEAD_STEP waiting 2"*)
        sleep 5
        id=$(pending)
        as_owner "$api/v1/pair/requests" >"$out/requests_2.json"
        code=$(as_owner -o "$out/approved.json" -w '%{http_code}' -X POST "$api/v1/pair/requests/$id/approve" \
          --data '{"role":"viewer","permissions":{"live":true,"history":false}}')
        echo "approve $id as viewer: $code" | tee -a "$out/curl.txt"
        ;;
    esac
  done
) </dev/null &
answerer=$!

status=0
tool/capture_shots.sh "$device" "$out" integration_test/pair_request_test.dart \
  --dart-define=PAIR_URI="$PAIR" | tee "$log" || status=$?

as_owner "$api/v1/audit?limit=20" >"$out/audit.json"
as_owner "$api/v1/devices" >"$out/devices.json"
echo "journey exit: $status" | tee -a "$out/curl.txt"
exit "$status"
