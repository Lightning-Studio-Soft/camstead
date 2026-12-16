#!/usr/bin/env bash
# A camera driver through a fresh hub, against a real camera: the ONVIF
# driver (ADR 0020) by default, `BRAND=reolink` for the Reolink one (a
# regression check after driver changes). From the repo root in
# `nix develop .#rust` (README here):
#   [CAM_USER=…] CAM_PASS=… [BRAND=reolink] docs/qa/2026-10-12-onvif/onvif_qa.sh <camera host> <out dir>
# (CAM_USER defaults to admin.)
#
# The script is the hub's owner (no app, no cloud). It lists discovery, adds
# the camera with that brand, takes a snapshot, pans it right and back (never
# a siren), records a clip from a simulated detection (frames through the
# media engine from the driver's stream address), restarts the hub (the
# camera comes back from what was saved) and removes the camera. Pictures
# stay in private/; qa.txt has no password and no serial.
set -uo pipefail
CAM=${1:?camera host}
OUT=${2:?out dir}
: "${CAM_PASS:?set CAM_PASS to the password of CAM_USER (default admin)}"
BRAND=${BRAND:-onvif}
NAME="QA $BRAND"
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-12-onvif/private/run
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
# Other QA hubs may run here: PORT, UDP and DEV_PORT move this one.
PORT=${PORT:-18451} UDP=${UDP:-18561} DEV=${DEV_PORT:-8183}
API=https://127.0.0.1:$PORT
HUB=$ROOT/hub/target/debug/camstead-hub
hub_pid=
cleanup() { [ -n "$hub_pid" ] && kill "$hub_pid" 2>/dev/null; }
trap cleanup EXIT
: > "$OUT/qa.txt"
say() { printf '%s\n' "$*" | tee -a "$OUT/qa.txt"; }
fail() { say "FAIL: $*"; exit 1; }
call() { # method path [x: a JSON body on stdin] [curl options]: as the owner
  local method=$1 path=$2 body=()
  shift 2
  if [ "${1:-}" = x ]; then body=(--data-binary @-); shift; fi
  curl -ksS -X "$method" "$API$path" -H "Authorization: Bearer ${owner:-}" -H 'content-type: application/json' \
    "${body[@]}" "$@"
}
since() { awk -v a="$1" -v b="$(date +%s.%N)" 'BEGIN { printf "%.1f", b - a }'; }
field() { grep -o "\"$1\":\"[^\"]*\"" | head -1 | cut -d'"' -f4; }
# The hub log without its colours (they sit inside field names).
plain() { sed 's/\x1b\[[0-9;]*m//g' "${1:-$PRIV/hub.log}"; }
log_has() { plain | grep -q "$1"; }
wait_log() { # pattern seconds
  for _ in $(seq 1 "$2"); do log_has "$1" && return 0; sleep 1; done
  return 1
}
start_hub() {
  RUST_LOG=info,str0m=warn,camstead_onvif=debug,camstead_reolink=debug "$HUB" --data-dir "$PRIV/hub" --port $PORT --udp-port $UDP \
    --no-cloud --dev-http 127.0.0.1:$DEV run >> "$PRIV/hub.log" 2>&1 &
  hub_pid=$!
  for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && return 0; sleep 0.5; done
  fail "the hub didn't start"
}

(cd "$ROOT/hub" && cargo build -q -p camstead-hub) || exit 1
start_hub
link=$("$HUB" --data-dir "$PRIV/hub" --port $PORT --no-cloud pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(printf '{"code":"%s","deviceName":"Owner (QA)","platform":"desktop"}' "$code" | call POST /v1/pair x | field token)
[ -n "$owner" ] || fail "the owner couldn't pair"
say "1. a fresh hub (no cloud), paired as its owner"

t=$(date +%s.%N)
devices=$(call GET /v1/discovery)
say "2. discovery ($(since "$t") s):"
printf '%s' "$devices" | grep -o '{[^{}]*"host":"[^"]*"[^{}]*}' | sed -E 's/"(name|model)":"[^"]*"/"\1":…/g; s/^/   /' | tee -a "$OUT/qa.txt"
# ADDRESS_ONLY=1: a camera given as host:port, added by address (the virtual
# ONVIF camera on this machine, virtual_onvif_qa.sh).
if [ -z "${ADDRESS_ONLY:-}" ]; then
  printf '%s' "$devices" | grep -q "\"host\":\"$CAM\"" || fail "discovery missed $CAM"
fi

t=$(date +%s.%N)
camera=$(printf '{"brand":"%s","host":"%s","username":"%s","password":"%s","name":"%s"}' \
  "$BRAND" "$CAM" "${CAM_USER:-admin}" "$CAM_PASS" "$NAME" | call POST /v1/cameras x)
added=$(since "$t")
id=$(printf '%s' "$camera" | field id)
[ -n "$id" ] || fail "adding as $BRAND: $(printf '%s' "$camera" | head -c 300)"
say "3. added as $BRAND in $added s: brand $(printf '%s' "$camera" | field brand), model $(printf '%s' "$camera" | field model), firmware $(printf '%s' "$camera" | field firmware)"
say "   capabilities $(printf '%s' "$camera" | grep -o '"capabilities":{[^}]*}[^}]*}' | head -1)"
say "   streams $(printf '%s' "$camera" | grep -o '"id":"\(main\|sub\)"[^}]*' | tr '\n' ' ')"

wait_log "streaming source=$NAME" 40 || fail "no stream from the driver's address"
say "4. the hub streams from the driver's address: $(plain | grep -o "streaming source=$NAME/[a-z]*" | sort -u | tr '\n' ' ')"

# The E1 Pro's web server (snapshots) takes up to ~20 s while it streams
# (AGENTS.md → Traps): up to three tries.
for try in 1 2 3; do
  t=$(date +%s.%N)
  code=$(curl -ksS -o "$PRIV/snapshot.jpg" -w '%{http_code}' --max-time 60 "$API/v1/cameras/$id/snapshot?stream=sub" \
    -H "Authorization: Bearer $owner")
  magic=$(head -c 2 "$PRIV/snapshot.jpg" | od -An -tx1 | tr -d ' ')
  say "5. snapshot, try $try: HTTP $code in $(since "$t") s, $(stat -c %s "$PRIV/snapshot.jpg") bytes, starts $magic (kept in private/)"
  [ "$code" = 200 ] && [ "$magic" = ffd8 ] && break
  [ "$try" = 3 ] && fail "no snapshot"
  sleep 5
done

ptz() { printf '%s' "$1" | call POST "/v1/cameras/$id/ptz" x -o /dev/null -w '%{http_code}'; }
if printf '%s' "$camera" | grep -q '"ptz":null'; then
  say "6. PTZ: the camera has none; asked anyway: $(ptz '{"action":"move","direction":"right","speed":32}') (409 expected)"
else
  r1=$(ptz '{"action":"move","direction":"right","speed":32}'); sleep 1; s1=$(ptz '{"action":"stop"}')
  r2=$(ptz '{"action":"move","direction":"left","speed":32}'); sleep 1; s2=$(ptz '{"action":"stop"}')
  say "6. PTZ right $r1, stop $s1, left $r2, stop $s2"
  [ "$r1$s1$r2$s2" = 204204204204 ] || fail "PTZ"
fi

# ONVIF v2 (ADR 0051), reads only: presets, the home position, the codec.
code_of() { call GET "$1" -o /dev/null -w '%{http_code}'; }
say "6b. reads: presets HTTP $(code_of "/v1/cameras/$id/ptz/presets"), home position HTTP $(code_of "/v1/cameras/$id/ptz/guard"), codec HTTP $(code_of "/v1/cameras/$id/codec") (409: the camera has none to show)"

sleep 5
curl -sS -o /dev/null -X POST "http://127.0.0.1:$DEV/dev/cameras/$id/simulate/person" || fail "simulate"
wait_log "clip done" 60 || fail "no clip"
say "7. a simulated person recorded: $(plain | grep -o 'clip done.*' | sed 's/clip=[^ ]* //' | head -1)"

real=$(plain | grep -o "event started camera=$NAME kind=\"[a-z]*\"" | grep -v person | head -1)
say "8. the camera's own events while panning: ${real:-none in this run, pans do not always trip it}"

kill "$hub_pid"; wait "$hub_pid" 2>/dev/null; hub_pid=
mv "$PRIV/hub.log" "$PRIV/hub.log.1"
start_hub
for _ in $(seq 1 60); do
  status=$(call GET "/v1/cameras/$id" | field status)
  [ "$status" = online ] && break
  sleep 1
done
say "9. after a restart, from what was saved: status $status"
[ "$status" = online ] || fail "not back online"
wait_log "streaming source=$NAME" 40 && say "   streaming again"

code=$(call DELETE "/v1/cameras/$id" -o /dev/null -w '%{http_code}')
say "10. removed: HTTP $code"
echo "$(plain "$PRIV/hub.log.1" | grep -c 'ONVIF call') before the restart, $(plain | grep -c 'ONVIF call') after" | sed 's/^/   ONVIF calls logged: /' | tee -a "$OUT/qa.txt"
say "PASS"
