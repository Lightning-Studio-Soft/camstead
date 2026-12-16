#!/usr/bin/env bash
# The MQTT bridge with a real Home Assistant (ADR 0022). A fresh Home
# Assistant 2026.9 (nixpkgs, home-assistant.nix) is onboarded and given the
# MQTT integration through its API; the hub console with demo cameras (no
# real camera; their sirens do nothing) publishes to the same mosquitto.
# Checks what Home Assistant made of the discovery configs and drives the hub
# through Home Assistant's own services. Text only.
#
# From the repo root:
#   nix develop .#rust -c docs/qa/2026-10-12-mqtt/ha_qa.sh docs/qa/2026-10-12-mqtt/private/ha
#
# Ports: MQTT_PORT (18831), DEV_PORT (18183), HA_PORT (18123).
set -euo pipefail

OUT=${1:?usage: ha_qa.sh <out dir>}
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../../.." && pwd)
PORT=${MQTT_PORT:-18831}
DEV=${DEV_PORT:-18183}
HA_PORT=${HA_PORT:-18123}
HA="http://127.0.0.1:$HA_PORT"
MQTT_USER=camstead
MQTT_PASS="qa-$(od -An -N8 -tx1 /dev/urandom | tr -d ' \n')"
HA_PASS="qa-$(od -An -N8 -tx1 /dev/urandom | tr -d ' \n')"

mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
WORK="$OUT/work"
rm -rf "$WORK" "$OUT"/*.log "$OUT"/*.txt "$OUT"/*.json
mkdir -p "$WORK/ha"
export TMPDIR="$ROOT/hub/target/tmp"
mkdir -p "$TMPDIR"

MOSQ="$(nix build --no-link --print-out-paths nixpkgs#mosquitto)/bin"
HASS="$(nix build --impure --no-link --print-out-paths -f "$HERE/home-assistant.nix" 2> /dev/null)/bin/hass-qa"
PIDS=()
cleanup() {
  for p in "${PIDS[@]}"; do kill "$p" 2> /dev/null || true; done
  exec 3>&- || true
  rm -rf "$WORK"
}
trap cleanup EXIT

RESULTS="$OUT/results.txt"
FAILED=0
pass() { echo "PASS  $*" | tee -a "$RESULTS"; }
fail() { echo "FAIL  $*" | tee -a "$RESULTS"; FAILED=1; }
step() { echo "== $*" | tee -a "$RESULTS"; }

# --- mosquitto, with a password
"$MOSQ/mosquitto_passwd" -b -c "$WORK/passwd" "$MQTT_USER" "$MQTT_PASS"
chmod 600 "$WORK/passwd"
printf 'listener %s 127.0.0.1\nallow_anonymous false\npassword_file %s\nlog_dest file %s\n' \
  "$PORT" "$WORK/passwd" "$OUT/mosquitto.log" > "$WORK/mosquitto.conf"
"$MOSQ/mosquitto" -c "$WORK/mosquitto.conf" &
PIDS+=($!)
# What crosses the broker, Home Assistant's commands included.
sleep 0.5
"$MOSQ/mosquitto_sub" -h 127.0.0.1 -p "$PORT" -u "$MQTT_USER" -P "$MQTT_PASS" -F '%I %r %t %p' \
  -t 'camstead/#' -t 'homeassistant/status' -T 'camstead/camera/+/snapshot' >> "$OUT/topics.log" 2> /dev/null &
PIDS+=($!)

# --- Home Assistant: onboarded, with the MQTT integration on that broker
step "Home Assistant $("$HASS" --version)"
printf 'homeassistant:\n  name: QA\n  unit_system: metric\n  time_zone: UTC\n  latitude: 0\n  longitude: 0\n  elevation: 0\nhttp:\n  server_host: 127.0.0.1\n  server_port: %s\napi:\nconfig:\nonboarding:\nlogger:\n  default: warning\n  logs:\n    homeassistant.components.mqtt: info\n' \
  "$HA_PORT" > "$WORK/ha/configuration.yaml"
"$HASS" -c "$WORK/ha" --skip-pip >> "$OUT/home-assistant.log" 2>&1 &
PIDS+=($!)
for _ in $(seq 120); do
  [ "$(curl -s -o /dev/null -w '%{http_code}' "$HA/api/onboarding")" = 200 ] && break
  sleep 0.5
done
code=$(curl -sf -X POST "$HA/api/onboarding/users" -H 'content-type: application/json' \
  -d "{\"client_id\":\"$HA/\",\"name\":\"QA\",\"username\":\"qa\",\"password\":\"$HA_PASS\",\"language\":\"en\"}" | jq -r .auth_code)
TOKEN=$(curl -sf -X POST "$HA/auth/token" -d "grant_type=authorization_code&code=$code&client_id=$HA/" | jq -r .access_token)
api() { curl -sf -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' "$@"; }
flow=$(api -X POST "$HA/api/config/config_entries/flow" -d '{"handler":"mqtt"}' | jq -r .flow_id)
entry=$(api -X POST "$HA/api/config/config_entries/flow/$flow" -d "{\"broker\":\"127.0.0.1\",\"port\":$PORT,\"protocol\":\"5\",\"username\":\"$MQTT_USER\",\"password\":\"$MQTT_PASS\",\"other_settings\":{\"set_client_cert\":false,\"set_ca_cert\":\"off\",\"transport\":\"tcp\"}}")
[ "$(jq -r .type <<< "$entry")" = create_entry ] && pass "Home Assistant's MQTT integration is set up on mosquitto" || fail "MQTT config flow: $entry"

# Entities by friendly name.
states() { api "$HA/api/states"; }
state_of() { states | jq -r --arg n "$1" '.[] | select(.attributes.friendly_name == $n) | .state'; }
entity_of() { states | jq -r --arg n "$1" '.[] | select(.attributes.friendly_name == $n) | .entity_id'; }
# until_state <friendly name> <state> <seconds> <what>
until_state() {
  for _ in $(seq $(($3 * 5))); do
    if [ "$(state_of "$1")" = "$2" ]; then pass "$4"; return 0; fi
    sleep 0.2
  done
  fail "$4 (\"$1\" is \"$(state_of "$1")\")"
}
service() { api -X POST "$HA/api/services/$1" -d "$2" > /dev/null; }

# --- the hub console with demo cameras, on the same broker
step "The hub"
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --example dev_demo)
mkfifo "$WORK/demo.in"
exec 3<> "$WORK/demo.in"
CAMSTEAD_MQTT_URL="mqtt://$MQTT_USER:$MQTT_PASS@127.0.0.1:$PORT" \
  "$ROOT/hub/target/debug/examples/dev_demo" "$DEV" <&3 >> "$OUT/hub.log" 2>&1 &
DEMO=$!
PIDS+=("$DEMO")

step "1. What Home Assistant made of the discovery"
until_state "Camstead Home Mode" home 30 "select \"Camstead Home Mode\" = home"
sleep 2
states | jq -r '[.[] | select(.entity_id | test("^(select|binary_sensor|image|switch|light)\\."))]
  | sort_by(.entity_id) | .[] | "\(.entity_id)\t\(.state)\t\(.attributes.friendly_name)"' > "$OUT/entities-1.txt"
n=$(wc -l < "$OUT/entities-1.txt")
[ "$n" = 22 ] && pass "22 entities (the mode, and 6 + 4 + 8 + 3 for the four cameras)" || fail "entities: $n, expected 22"
for e in "Living Room Person:off" "Living Room Privacy mode:off" "Living Room Siren:off" "Front Door Visitor:off" \
  "Backyard Privacy mode:on" "Backyard Floodlight:off" "Backyard Vehicle:off" "Garage Motion:unavailable" "Garage Last event:unavailable"; do
  [ "$(state_of "${e%%:*}")" = "${e#*:}" ] && pass "\"${e%%:*}\" = ${e#*:}" || fail "\"${e%%:*}\" is \"$(state_of "${e%%:*}")\", expected ${e#*:}"
done
LIGHT=$(entity_of "Backyard Floodlight")
modes=$(api "$HA/api/states/$LIGHT" | jq -c .attributes.supported_color_modes)
[ "$modes" = '["brightness"]' ] && pass "the floodlight dims in Home Assistant ($modes)" || fail "floodlight color modes: $modes"
LIVING=$(curl -sf "http://127.0.0.1:$DEV/dev/cameras" | jq -r '.cameras[] | select(.name == "Living Room") | .id')
# The devices, as Home Assistant's device registry has them.
api -X POST "$HA/api/template" -d '{"template":"{% for d in [\"Camstead Home Mode\",\"Backyard Floodlight\",\"Living Room Person\"] %}{% set e = states | selectattr(\"name\",\"eq\",d) | map(attribute=\"entity_id\") | first %}{{ device_attr(e, \"name\") }} | {{ device_attr(e, \"manufacturer\") }} | {{ device_attr(e, \"model\") }} | {{ device_attr(e, \"sw_version\") }} | via {{ device_attr(e, \"via_device_id\") is not none }}\n{% endfor %}"}' > "$OUT/devices.txt" || true
grep -q "^Backyard | Demo | RLC-811A | v3.1.0.2368 | via True" "$OUT/devices.txt" && pass "Backyard is a device: Demo RLC-811A, firmware v3.1.0.2368, via the hub" || fail "devices: $(cat "$OUT/devices.txt")"
grep -q "^Camstead Home | Camstead | Camstead hub | 0.1.0 | via False" "$OUT/devices.txt" && pass "the hub is a device: Camstead hub 0.1.0" || fail "hub device: $(cat "$OUT/devices.txt")"

step "2. A detection and its picture"
ffmpeg -loglevel error -y -f lavfi -i testsrc2=size=640x360 -frames:v 1 "$WORK/picture.jpg"
size=$(stat -c %s "$WORK/picture.jpg")
curl -sf -X POST --data-binary @"$WORK/picture.jpg" "http://127.0.0.1:$DEV/dev/cameras/$LIVING/simulate/person"
until_state "Living Room Person" on 5 "a person in Living Room: \"Living Room Person\" on"
IMAGE=$(entity_of "Living Room Last event")
for _ in $(seq 25); do
  got=$(api "$HA/api/image_proxy/$IMAGE" | wc -c)
  [ "$got" = "$size" ] && break
  sleep 0.2
done
[ "$got" = "$size" ] && pass "\"Living Room Last event\" shows the event's picture ($got bytes, a test pattern)" || fail "image: $got bytes, expected $size"
until_state "Living Room Person" off 12 "off when the detection ends"

step "3. Home Assistant drives the hub"
service select/select_option "{\"entity_id\":\"$(entity_of "Camstead Home Mode")\",\"option\":\"away\"}"
until_state "Camstead Home Mode" away 5 "select.select_option away: the select shows away"
[ "$(curl -sf "http://127.0.0.1:$DEV/dev/hub" | jq -r .mode)" = away ] && pass "the hub is in Away mode" || fail "the hub's mode"
service switch/turn_off "{\"entity_id\":\"$(entity_of "Backyard Privacy mode")\"}"
until_state "Backyard Privacy mode" off 10 "switch.turn_off Backyard privacy mode: off"
service light/turn_on "{\"entity_id\":\"$LIGHT\",\"brightness_pct\":50}"
until_state "Backyard Floodlight" on 10 "light.turn_on at 50 %: the floodlight on"
b=$(api "$HA/api/states/$LIGHT" | jq -r .attributes.brightness)
sent=$(grep -F "/light/set " "$OUT/topics.log" | tail -1 | cut -d' ' -f4-)
pass "Home Assistant sent $sent; it shows brightness $b/255"
service switch/turn_on "{\"entity_id\":\"$(entity_of "Living Room Siren")\"}"
until_state "Living Room Siren" on 5 "switch.turn_on Living Room siren (a demo camera: no sound): on"
until_state "Living Room Siren" off 15 "off again after its 10 s"

step "4. A camera removed"
echo "remove Garage" >&3
for _ in $(seq 25); do
  left=$(states | jq '[.[] | select(.attributes.friendly_name // "" | startswith("Garage"))] | length')
  [ "$left" = 0 ] && break
  sleep 0.2
done
[ "$left" = 0 ] && pass "Garage's entities are gone from Home Assistant" || fail "$left Garage entities left"

step "5. The hub vanishes"
kill -9 "$DEMO"
until_state "Camstead Home Mode" unavailable 5 "kill -9 the hub: \"Camstead Home Mode\" unavailable (its last will)"
until_state "Backyard Floodlight" unavailable 5 "and every camera's entities: \"Backyard Floodlight\" unavailable"
states | jq -r '[.[] | select(.entity_id | test("^(select|binary_sensor|image|switch|light)\\."))]
  | sort_by(.entity_id) | .[] | "\(.entity_id)\t\(.state)"' > "$OUT/entities-2.txt"

step "6. Home Assistant's own log"
errors=$(grep -E "ERROR|WARNING" "$OUT/home-assistant.log" | grep -ic "mqtt\|discovery\|camstead" || true)
[ "$errors" = 0 ] && pass "no MQTT or discovery warning in Home Assistant's log" || fail "$errors MQTT/discovery warnings: see home-assistant.log"
if grep -rqF -- "$MQTT_PASS" "$OUT"/hub.log "$OUT"/topics.log; then fail "the broker password is in the hub's log"; else pass "the broker password is in no hub log"; fi

echo | tee -a "$RESULTS"
echo "$(grep -c "^PASS" "$RESULTS") passed, $(grep -c "^FAIL" "$RESULTS" || true) failed" | tee -a "$RESULTS"
exit "$FAILED"
