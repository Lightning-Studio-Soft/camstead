#!/usr/bin/env bash
# PTZ presets and guard, siren and light settings through a fresh hub's API
# on a real camera (README here), from the repo root in
# `nix develop .#rust`, holding the shared camera lock:
#   app/tool/lock.sh camera docs/qa/2026-10-17-ptz-siren-light/hub_api_qa.sh <out dir> <camera host>
# CAM_USER (default admin) and CAM_PASS: the camera's login (admin with an
# empty CAM_PASS: a reset camera's factory login).
#
# The hub (--no-cloud) adds the camera as a Reolink, then:
#   1. checks capabilities (ptz presets/guard/tracking/calibrate, no patrol,
#      sirenSettings, no floodlight);
#   2. presets: saves the current position, turns right, goes back to the
#      preset and reads the position (the console's /dev/cameras/{id}/ptz),
#      deletes it;
#   3. guard: its return time +10 s, read back, put back;
#   4. patrol and light settings answer 409 unsupported;
#   5. siren settings: plays (the hub's), then the volume -5, read back,
#      both put back; GET equals before;
# then removes the camera. Never the siren, never a guard turn, never a
# calibration. One request at a time. A deleted preset slot gets its
# factory name back by itself (the probe checks it after; README).
# Ports: hub 18845 (UDP 18855, console 18885).
set -uo pipefail
OUT=${1:?out dir}
HOST=${2:?camera host}
PASS=${CAM_PASS-}
CAM_USER=${CAM_USER:-admin}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-17-ptz-siren-light/private/hub
rm -rf "$PRIV"
mkdir -p "$PRIV/data" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=18845 UDP=18855 DEV=18885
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
  curl -ksS --max-time 70 -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" -H 'content-type: application/json' ${3:+-d "$3"}
}
status() { # method path [json]: the HTTP status only
  curl -ksS --max-time 70 -o /dev/null -w '%{http_code}' -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" \
    -H 'content-type: application/json' ${3:+-d "$3"}
}
position() { curl -sS "http://127.0.0.1:$DEV/dev/cameras/$cam/ptz" | jq -c '[.pan, .tilt]'; }
settled() { # the position once two readings 0.4 s apart agree
  local a b
  a=$(position)
  for _ in $(seq 1 60); do
    sleep 0.4
    b=$(position)
    [ "$a" = "$b" ] && { printf '%s' "$b"; return; }
    a=$b
  done
  printf '%s' "$b"
}
eq() { [ "$1" = "$2" ]; }
near() { # [p,t] [p,t] tolerance
  local d
  d=$(jq -n --argjson a "$1" --argjson b "$2" '[($a[0]-$b[0]|fabs), ($a[1]-$b[1]|fabs)] | max')
  [ "$d" -le "$3" ]
}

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
printf '%s' "$r" | jq -S .capabilities > "$OUT/capabilities.json"
check "capabilities.ptz: presets, guard, tracking, calibrate; no patrol" eq \
  "$(printf '%s' "$r" | jq -c '.capabilities.ptz | [.presets, .guard, .tracking, .calibrate, (.patrol // false)]')" \
  '[true,true,true,true,false]'
check "capabilities.sirenSettings, no floodlight" eq \
  "$(printf '%s' "$r" | jq -c '.capabilities | [.sirenSettings, .light, (.lightSettings // false)]')" '[true,false,false]'

C=/v1/cameras/$cam
# Presets.
hub GET "$C/ptz/presets" | jq -S . > "$OUT/before-presets.json"
say "GET ptz/presets: $(jq -c '{presets, maxPresets, maxNameLength}' "$OUT/before-presets.json")"
start=$(settled)
say "position at the start: $start"
saved=$(hub POST "$C/ptz/presets" '{"name":"Camstead QA hub"}')
say "POST ptz/presets: $saved"
id=$(printf '%s' "$saved" | jq .id)
check "the preset is listed" eq "$(hub GET "$C/ptz/presets" | jq -c "[.presets[] | select(.id == $id) | .name]")" '["Camstead QA hub"]'
hub POST "$C/ptz" '{"action":"move","direction":"right","speed":16}' > /dev/null
sleep 1
hub POST "$C/ptz" '{"action":"stop"}' > /dev/null
away=$(settled)
say "turned right to $away"
check "it turned" sh -c "[ '$away' != '$start' ]"
check "go to the preset (204)" eq "$(status POST "$C/ptz" "{\"action\":\"preset\",\"preset\":$id}")" 204
sleep 0.5
back=$(settled)
say "at the preset: $back (saved at $start)"
check "back within 12 steps" near "$back" "$start" 12
check "delete it (204)" eq "$(status DELETE "$C/ptz/presets/$id")" 204
check "the list is as before" diff -q "$OUT/before-presets.json" <(hub GET "$C/ptz/presets" | jq -S .)

# Guard: its return time only (a saved guard position can't be forgotten).
hub GET "$C/ptz/guard" | jq -S . > "$OUT/before-guard.json"
say "GET ptz/guard: $(jq -c . "$OUT/before-guard.json")"
grev=$(jq -r .revision "$OUT/before-guard.json")
secs=$(jq .returnAfter.value "$OUT/before-guard.json")
check "switching it on without a position is refused (400)" eq "$(status PUT "$C/ptz/guard" "{\"revision\":\"$grev\",\"enabled\":true}")" 400
g=$(hub PUT "$C/ptz/guard" "{\"revision\":\"$grev\",\"returnAfter\":$((secs + 10))}")
check "read back: return after $((secs + 10)) s" eq "$(printf '%s' "$g" | jq .returnAfter.value)" $((secs + 10))
hub PUT "$C/ptz/guard" "{\"revision\":$(printf '%s' "$g" | jq .revision),\"returnAfter\":$secs}" > /dev/null
check "guard put back: GET equals before" diff -q "$OUT/before-guard.json" <(hub GET "$C/ptz/guard" | jq -S .)

check "patrol: 409 (ptzPatrol ver 0)" eq "$(status GET "$C/ptz/patrol")" 409
check "light settings: 409 (no floodlight)" eq "$(status GET "$C/light-settings")" 409

# Siren settings: nothing plays.
hub GET "$C/siren-settings" | jq -S . > "$OUT/before-siren.json"
say "GET siren-settings: $(jq -c '{enabled, volume, plays, schedule: [.schedule[] | {kind, hours: (.hours | [scan("1")] | length)}]}' "$OUT/before-siren.json")"
srev=$(jq -r .revision "$OUT/before-siren.json")
vol=$(jq .volume.value "$OUT/before-siren.json")
plays=$(jq .plays.value "$OUT/before-siren.json")
check "plays 11 is refused (400)" eq "$(status PUT "$C/siren-settings" "{\"revision\":\"$srev\",\"plays\":11}")" 400
s=$(hub PUT "$C/siren-settings" "{\"revision\":\"$srev\",\"plays\":3}")
check "read back: plays 3, the camera's part as it was" eq \
  "$(printf '%s' "$s" | jq -c '[.plays.value, .volume.value, .enabled]')" "[3,$vol,$(jq .enabled "$OUT/before-siren.json")]"
s=$(hub PUT "$C/siren-settings" "{\"revision\":$(printf '%s' "$s" | jq .revision),\"volume\":$((vol - 5))}")
check "read back: volume $((vol - 5))" eq "$(printf '%s' "$s" | jq .volume.value)" $((vol - 5))
hub PUT "$C/siren-settings" "{\"revision\":$(printf '%s' "$s" | jq .revision),\"volume\":$vol,\"plays\":$plays}" > /dev/null
check "siren put back: GET equals before (revision too)" diff -q "$OUT/before-siren.json" <(hub GET "$C/siren-settings" | jq -S .)
say "position at the end: $(settled)"

sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -ciE "panic|error" > "$PRIV/errors.txt"
say "hub log lines with an error: $(cat "$PRIV/errors.txt")"
say "$failures failure(s)"
[ "$failures" = 0 ]
