#!/usr/bin/env bash
# Detection settings and privacy masks through a fresh hub's API on the
# real camera (README here), from the repo root in `nix develop .#rust`,
# holding the shared camera lock:
#   app/tool/lock.sh camera docs/qa/2026-10-17-detection/hub_api_qa.sh <out dir> <camera host>
# CAM_USER (default admin) and CAM_PASS: the camera's login (admin with an
# empty CAM_PASS: a reset camera's factory login).
#
# The hub (--no-cloud) adds the camera as a Reolink, then:
#   1. checks capabilities.detectionSettings and privacyMasks;
#   2. GET /detection and /privacy-masks (saved as before-*.json);
#   3. a stale revision and an out-of-range value are refused;
#   4. PUT person sensitivity +1 and its zone without the top row, read back;
#   5. PUT one mask area, read back;
#   6. puts both back as they were and checks GET equals before-*.json.
# One request at a time; never the siren. The JSON has no pictures or
# secrets; the hub log stays in private/. Ports: hub 18844 (UDP 18854,
# console 18884).
set -uo pipefail
OUT=${1:?out dir}
HOST=${2:?camera host}
PASS=${CAM_PASS-}
CAM_USER=${CAM_USER:-admin}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-17-detection/private/hub
rm -rf "$PRIV"
mkdir -p "$PRIV/data" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=18844 UDP=18854 DEV=18884
API=https://127.0.0.1:$PORT
pids=()
cleanup() {
  [ -n "${cam:-}" ] && hub DELETE "/v1/cameras/$cam" > /dev/null 2>&1
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
}
trap cleanup EXIT
: > "$OUT/hub_api.txt"
say() { printf '%s\n' "$*" | tee -a "$OUT/hub_api.txt"; }
failures=0
check() { # label condition…
  local label=$1; shift
  if "$@"; then say "ok    $label"; else say "FAIL  $label"; failures=$((failures + 1)); fi
}
hub() { # method path [json]: as the hub's owner
  curl -ksS -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" -H 'content-type: application/json' ${3:+-d "$3"}
}
status() { # method path json: the HTTP status only
  curl -ksS -o /dev/null -w '%{http_code}' -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" \
    -H 'content-type: application/json' -d "$3"
}
eq() { [ "$1" = "$2" ]; }

(cd "$ROOT/hub" && cargo build -q -p camstead-hub) || exit 1
RUST_LOG=info,str0m=warn "$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/data" --no-cloud \
  --port $PORT --udp-port $UDP --dev-http 127.0.0.1:$DEV run > "$PRIV/hub.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
link=$("$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/data" --port $PORT pair 2>/dev/null |
  grep -o 'camstead://pair?[^ ]*' | head -1)
code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(hub POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | jq -r .token)
[ -n "$owner" ] && [ "$owner" != null ] || { say "the owner couldn't pair"; exit 1; }
body=$(jq -n --arg h "$HOST" --arg p "$PASS" --arg u "$CAM_USER" '{brand:"reolink",host:$h,username:$u,password:$p,name:"QA camera"}')
r=$(hub POST /v1/cameras "$body")
cam=$(printf '%s' "$r" | jq -r .id)
[ -n "$cam" ] && [ "$cam" != null ] || { say "no camera: $(printf '%s' "$r" | head -c 300)"; exit 1; }
say "camera $(printf '%s' "$r" | jq -r .model) $(printf '%s' "$r" | jq -r .firmware)"
check "capabilities.detectionSettings" eq "$(printf '%s' "$r" | jq .capabilities.detectionSettings)" true
check "capabilities.privacyMasks" eq "$(printf '%s' "$r" | jq .capabilities.privacyMasks)" true

D=/v1/cameras/$cam/detection
M=/v1/cameras/$cam/privacy-masks
t0=$(date +%s%3N)
hub GET "$D" | jq -S . > "$OUT/before-detection.json"
say "GET detection: $(( $(date +%s%3N) - t0 )) ms, kinds $(jq -c '[.types[].kind]' "$OUT/before-detection.json")"
hub GET "$M" | jq -S . > "$OUT/before-masks.json"
say "GET privacy-masks: $(jq -c '{enabled, maxAreas, areas: (.areas | length)}' "$OUT/before-masks.json")"

person=$(jq -c '.types[] | select(.kind == "person")' "$OUT/before-detection.json")
rev=$(printf '%s' "$person" | jq -r .revision)
sens=$(printf '%s' "$person" | jq .sensitivity.value)
cells=$(printf '%s' "$person" | jq -r .zone.cells)
cols=$(printf '%s' "$person" | jq .zone.cols)
top=$(printf '%0.s0' $(seq 1 "$cols"))
edited="$top${cells:$cols}"
check "a stale revision is refused (409)" eq "$(status PUT "$D" "{\"kind\":\"person\",\"revision\":\"0\",\"sensitivity\":1}")" 409
check "sensitivity 101 is refused (400)" eq "$(status PUT "$D" "{\"kind\":\"person\",\"revision\":\"$rev\",\"sensitivity\":101}")" 400
check "nothing changed meanwhile" eq "$(hub GET "$D" | jq -S . | md5sum)" "$(md5sum < "$OUT/before-detection.json")"

t0=$(date +%s%3N)
after=$(hub PUT "$D" "$(jq -nc --arg r "$rev" --arg z "$edited" --argjson s $((sens + 1)) '{kind:"person",revision:$r,sensitivity:$s,zone:$z}')")
say "PUT person sensitivity $sens -> $((sens + 1)), zone without its top row: $(( $(date +%s%3N) - t0 )) ms"
changed=$(printf '%s' "$after" | jq -c '.types[] | select(.kind == "person")')
check "read back: sensitivity $((sens + 1))" eq "$(printf '%s' "$changed" | jq .sensitivity.value)" $((sens + 1))
check "read back: the top row is out of the zone" eq "$(printf '%s' "$changed" | jq -r .zone.cells)" "$edited"
check "read back: motion and pets untouched" eq \
  "$(printf '%s' "$after" | jq -S -c '[.types[] | select(.kind != "person")]')" \
  "$(jq -S -c '[.types[] | select(.kind != "person")]' "$OUT/before-detection.json")"
rev=$(printf '%s' "$changed" | jq -r .revision)
back=$(hub PUT "$D" "$(jq -nc --arg r "$rev" --arg z "$cells" --argjson s "$sens" '{kind:"person",revision:$r,sensitivity:$s,zone:$z}')")
printf '%s' "$back" | jq -S . > "$OUT/after-detection.json"
check "detection put back: GET equals before (revisions too)" diff -q "$OUT/before-detection.json" <(hub GET "$D" | jq -S .)

mrev=$(jq -r .revision "$OUT/before-masks.json")
areas=$(jq -c .areas "$OUT/before-masks.json")
enabled=$(jq .enabled "$OUT/before-masks.json")
check "five areas are refused (400)" eq "$(status PUT "$M" "{\"revision\":\"$mrev\",\"enabled\":true,\"areas\":[$(printf '{"x":0,"y":0,"width":0.1,"height":0.1},%.0s' 1 2 3 4){\"x\":0,\"y\":0,\"width\":0.1,\"height\":0.1}]}")" 400
withone=$(jq -c '. + [{"x":0.05,"y":0.05,"width":0.2,"height":0.2}]' <<< "$areas")
after=$(hub PUT "$M" "{\"revision\":\"$mrev\",\"enabled\":true,\"areas\":$withone}")
say "PUT privacy-masks with a 20 % area at the top left: $(printf '%s' "$after" | jq -c '{enabled, areas}')"
check "read back: the area is on" eq "$(printf '%s' "$after" | jq -c '[.enabled, (.areas | length)]')" "[true,$(jq length <<< "$withone")]"
mrev=$(printf '%s' "$after" | jq -r .revision)
hub PUT "$M" "{\"revision\":\"$mrev\",\"enabled\":$enabled,\"areas\":$areas}" | jq -S . > "$OUT/after-masks.json"
check "masks put back: GET equals before" diff -q "$OUT/before-masks.json" <(hub GET "$M" | jq -S .)

sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -ciE "panic|error" > "$PRIV/errors.txt"
say "hub log lines with an error: $(cat "$PRIV/errors.txt")"
say "$failures failure(s)"
[ "$failures" = 0 ]
