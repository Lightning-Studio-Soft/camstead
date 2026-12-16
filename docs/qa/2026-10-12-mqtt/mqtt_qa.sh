#!/usr/bin/env bash
# MQTT bridge QA (ADR 0022) against a real mosquitto. The hub console with
# demo cameras (no real camera; their sirens do nothing) publishes to a local
# broker that wants a password. mosquitto_sub records what Home Assistant
# would see; mosquitto_pub plays Home Assistant's commands. Text only.
#
# From the repo root:
#   nix develop .#rust -c docs/qa/2026-10-12-mqtt/mqtt_qa.sh docs/qa/2026-10-12-mqtt/private/run
#
# Needs nix (for mosquitto), curl, jq and ffmpeg (the dev shell has them).
# Ports: MQTT_PORT (18830) for the broker, DEV_PORT (18182) for the console.
set -euo pipefail

OUT=${1:?usage: mqtt_qa.sh <out dir>}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
PORT=${MQTT_PORT:-18830}
DEV=${DEV_PORT:-18182}
MQTT_USER=camstead
# A throwaway password: the run checks that no log ever shows it.
MQTT_PASS="qa-$(od -An -N8 -tx1 /dev/urandom | tr -d ' \n')"

mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
WORK="$OUT/work"
rm -rf "$WORK" "$OUT"/*.log "$OUT"/*.txt "$OUT"/*.json
mkdir -p "$WORK"
# /tmp is a small tmpfs on the dev machine (AGENTS.md).
export TMPDIR="$ROOT/hub/target/tmp"
mkdir -p "$TMPDIR"

MOSQ="$(nix build --no-link --print-out-paths nixpkgs#mosquitto)/bin"
PIDS=()
RECORDERS=()
cleanup() {
  for p in "${PIDS[@]}"; do kill "$p" 2>/dev/null || true; done
  exec 3>&- || true
  rm -rf "$WORK"
}
trap cleanup EXIT

RESULTS="$OUT/results.txt"
FAILED=0
pass() { echo "PASS  $*" | tee -a "$RESULTS"; }
fail() { echo "FAIL  $*" | tee -a "$RESULTS"; FAILED=1; }
mark() { wc -l < "$1"; }
# expect <file> <after line> <fixed text> <seconds> <what>
expect() {
  local file=$1 from=$2 text=$3 secs=$4 what=$5
  for _ in $(seq $((secs * 10))); do
    if tail -n +"$((from + 1))" "$file" | grep -Fq -- "$text"; then
      pass "$what"
      return 0
    fi
    sleep 0.1
  done
  fail "$what (no \"$text\" in $(basename "$file"))"
}

SUB=("$MOSQ/mosquitto_sub" -h 127.0.0.1 -p "$PORT" -u "$MQTT_USER" -P "$MQTT_PASS")
sub() { "${SUB[@]}" "$@"; }
pub() { "$MOSQ/mosquitto_pub" -h 127.0.0.1 -p "$PORT" -u "$MQTT_USER" -P "$MQTT_PASS" -q 1 "$@"; }
# Every retained topic (pictures aside), sorted.
retained() { { sub -t 'camstead/#' -t 'homeassistant/#' -T 'camstead/camera/+/snapshot' --retained-only -W 2 -F '%t' 2>/dev/null || true; } | sort; }
# One retained payload.
payload() { sub -t "$1" -C 1 -W 3 2>/dev/null || true; }

"$MOSQ/mosquitto_passwd" -b -c "$WORK/passwd" "$MQTT_USER" "$MQTT_PASS"
chmod 600 "$WORK/passwd"
cat > "$WORK/mosquitto.conf" <<EOF
listener $PORT 127.0.0.1
allow_anonymous false
password_file $WORK/passwd
persistence true
persistence_location $WORK/
log_dest file $OUT/mosquitto.log
connection_messages true
EOF

start_broker() {
  "$MOSQ/mosquitto" -c "$WORK/mosquitto.conf" &
  BROKER=$!
  PIDS+=("$BROKER")
  for _ in $(seq 50); do
    if (exec 9<>"/dev/tcp/127.0.0.1/$PORT") 2>/dev/null; then return 0; fi
    sleep 0.1
  done
  echo "mosquitto didn't start" >&2
  exit 1
}

# What Home Assistant would see: every topic with its retain flag, and the
# pictures' sizes. Started again after each broker restart. The binary
# itself goes in the background (not a function's subshell), so `kill` reaches it.
start_recorders() {
  for p in "${RECORDERS[@]}"; do kill "$p" 2>/dev/null || true; done
  RECORDERS=()
  "${SUB[@]}" -F '%I %r %t %p' -t 'camstead/#' -t 'homeassistant/#' -T 'camstead/camera/+/snapshot' \
    >> "$OUT/topics.log" 2>> "$WORK/recorders.err" &
  RECORDERS+=($!)
  PIDS+=($!)
  "${SUB[@]}" -F '%I %r %t %l bytes' -t 'camstead/camera/+/snapshot' >> "$OUT/pictures.log" 2>> "$WORK/recorders.err" &
  RECORDERS+=($!)
  PIDS+=($!)
  sleep 0.5
}

touch "$OUT/topics.log" "$OUT/pictures.log" "$OUT/hub.log"
echo "== mosquitto $("$MOSQ/mosquitto" -h | head -1 | awk '{print $3}'), password required" | tee -a "$RESULTS"
start_broker
start_recorders

echo "== building the hub console (dev_demo)" | tee -a "$RESULTS"
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --example dev_demo)
mkfifo "$WORK/demo.in"
exec 3<>"$WORK/demo.in"
CAMSTEAD_MQTT_URL="mqtt://$MQTT_USER:$MQTT_PASS@127.0.0.1:$PORT" \
  "$ROOT/hub/target/debug/examples/dev_demo" "$DEV" <&3 >> "$OUT/hub.log" 2>&1 &
DEMO=$!
PIDS+=("$DEMO")

echo "== 1. Discovery" | tee -a "$RESULTS"
expect "$OUT/topics.log" 0 "camstead/status online" 30 "the hub comes online (camstead/status online)"
cams=$(curl -sf "http://127.0.0.1:$DEV/dev/cameras")
id_of() { jq -r --arg n "$1" '.cameras[] | select(.name == $n) | .id' <<< "$cams"; }
HUB=$(curl -sf "http://127.0.0.1:$DEV/dev/hub" | jq -r .id)
LIVING=$(id_of "Living Room")
DOOR=$(id_of "Front Door")
BACKYARD=$(id_of Backyard)
GARAGE=$(id_of Garage)
NODE="camstead_$HUB"
{
  echo "hub        $HUB"
  for n in "Living Room" "Front Door" Backyard Garage; do printf '%-10s %s\n' "$n" "$(id_of "$n")"; done
} > "$OUT/ids.txt"
sleep 1
retained > "$OUT/retained-1.txt"
configs=$(grep -c '/config$' "$OUT/retained-1.txt" || true)
# Mode; Living Room 3 kinds + picture + privacy + siren; Front Door 3 + picture;
# Backyard 4 + picture + privacy + floodlight + siren; Garage 2 + picture.
if [ "$configs" = 22 ]; then pass "22 discovery configs: the hub's mode and 4 cameras"; else fail "discovery configs: $configs, expected 22"; fi
payload "homeassistant/select/$NODE/mode/config" > "$OUT/config-mode.json"
payload "homeassistant/light/$NODE/${BACKYARD}_light/config" > "$OUT/config-floodlight.json"
payload "homeassistant/binary_sensor/$NODE/${LIVING}_person/config" > "$OUT/config-person.json"
if [ "$(jq -c .supported_color_modes "$OUT/config-floodlight.json")" = '["brightness"]' ]; then
  pass "Backyard's floodlight dims (its first read had a brightness)"
else
  fail "Backyard's floodlight config: $(cat "$OUT/config-floodlight.json")"
fi
[ "$(payload "camstead/camera/$GARAGE/availability")" = offline ] && pass "Garage (unreachable) is offline" || fail "Garage availability"
[ "$(payload "camstead/camera/$LIVING/availability")" = online ] && pass "Living Room is online" || fail "Living Room availability"
[ "$(payload "camstead/camera/$BACKYARD/privacy")" = ON ] && pass "Backyard starts in privacy mode (ON)" || fail "Backyard privacy"
light=$(payload "camstead/camera/$BACKYARD/light")
[ "$light" = '{"brightness":80,"state":"OFF"}' ] && pass "Backyard's floodlight state: $light" || fail "floodlight state: $light"

echo "== 2. A detection and its picture" | tee -a "$RESULTS"
ffmpeg -loglevel error -y -f lavfi -i testsrc2=size=640x360 -frames:v 1 "$WORK/picture.jpg"
size=$(stat -c %s "$WORK/picture.jpg")
m=$(mark "$OUT/topics.log")
p=$(mark "$OUT/pictures.log")
curl -sf -X POST --data-binary @"$WORK/picture.jpg" "http://127.0.0.1:$DEV/dev/cameras/$LIVING/simulate/person"
expect "$OUT/topics.log" "$m" "camstead/camera/$LIVING/person ON" 5 "a person in Living Room: its sensor ON"
expect "$OUT/pictures.log" "$p" "camstead/camera/$LIVING/snapshot $size bytes" 5 "its event picture ($size bytes, a test pattern)"
expect "$OUT/topics.log" "$m" "camstead/camera/$LIVING/person OFF" 12 "then OFF when the detection ends (6 s)"

echo "== 3. Commands from Home Assistant" | tee -a "$RESULTS"
m=$(mark "$OUT/topics.log")
h=$(mark "$OUT/hub.log")
pub -t camstead/mode/set -m away
expect "$OUT/topics.log" "$m" "camstead/mode away" 5 "camstead/mode/set away: camstead/mode away"
[ "$(curl -sf "http://127.0.0.1:$DEV/dev/hub" | jq -r .mode)" = away ] && pass "the hub is in Away mode" || fail "the hub's mode"
expect "$OUT/hub.log" "$h" 'Home Assistant (MQTT)' 3 "the hub logs who changed it: Home Assistant (MQTT)"
pub -t "camstead/camera/$BACKYARD/privacy/set" -m OFF
expect "$OUT/topics.log" "$m" "camstead/camera/$BACKYARD/privacy OFF" 10 "Backyard privacy/set OFF: privacy OFF"
pub -t "camstead/camera/$BACKYARD/light/set" -m '{"state":"ON","brightness":30}'
expect "$OUT/topics.log" "$m" "camstead/camera/$BACKYARD/light {\"brightness\":30,\"state\":\"ON\"}" 10 "Backyard light/set ON at 30: read back ON at 30"
pub -t "camstead/camera/$LIVING/siren/set" -m ON
expect "$OUT/topics.log" "$m" "camstead/camera/$LIVING/siren ON" 5 "Living Room siren/set ON (a demo camera: no sound): siren ON"
expect "$OUT/topics.log" "$m" "camstead/camera/$LIVING/siren OFF" 15 "back to OFF after its 10 s"
h=$(mark "$OUT/hub.log")
pub -t camstead/mode/set -m vacation
pub -t "camstead/camera/$DOOR/siren/set" -m ON
expect "$OUT/hub.log" "$h" "command ignored" 3 "a bad mode is ignored and logged"
expect "$OUT/hub.log" "$h" "this camera can't do that" 3 "a siren command for Front Door (no siren) is ignored"

echo "== 4. A retained command never replays" | tee -a "$RESULTS"
m=$(mark "$OUT/topics.log")
pub -r -t camstead/mode/set -m home
expect "$OUT/topics.log" "$m" "camstead/mode home" 5 "a retained 'home' is forwarded live (MQTT's rule): the hub obeys"
pub -t camstead/mode/set -m away
expect "$OUT/topics.log" "$m" "camstead/mode away" 5 "then 'away' again"
h=$(mark "$OUT/hub.log")
kill -TERM "$BROKER"
wait "$BROKER" 2> /dev/null || true
start_broker
start_recorders
expect "$OUT/hub.log" "$h" "mqtt broker reachable again" 30 "the broker restarts with its retained messages; the hub reconnects"
expect "$OUT/hub.log" "$h" "ignoring a retained command" 5 "the retained 'home' comes back on subscription and is ignored"
sleep 1
[ "$(curl -sf "http://127.0.0.1:$DEV/dev/hub" | jq -r .mode)" = away ] && pass "the hub stays in Away mode" || fail "the hub's mode changed"
pub -r -n -t camstead/mode/set

echo "== 5. A broker that lost everything" | tee -a "$RESULTS"
h=$(mark "$OUT/hub.log")
kill -9 "$BROKER"
wait "$BROKER" 2> /dev/null || true
rm -f "$WORK"/mosquitto.db
start_broker
start_recorders
expect "$OUT/hub.log" "$h" "mqtt broker reachable again" 30 "an empty broker: the hub reconnects"
sleep 2
retained > "$OUT/retained-2.txt"
if diff -q "$OUT/retained-1.txt" "$OUT/retained-2.txt" > /dev/null; then
  pass "it publishes everything again ($(wc -l < "$OUT/retained-2.txt") retained topics, the same as at start)"
else
  fail "retained topics differ after the restart: $(diff "$OUT/retained-1.txt" "$OUT/retained-2.txt" | tr '\n' ' ')"
fi
h=$(mark "$OUT/hub.log")
pub -t homeassistant/status -m online
expect "$OUT/hub.log" "$h" "Home Assistant started" 5 "Home Assistant's birth message: everything published again"

echo "== 6. Removing a camera" | tee -a "$RESULTS"
m=$(mark "$OUT/topics.log")
echo "remove Garage" >&3
expect "$OUT/topics.log" "$m" "homeassistant/binary_sensor/$NODE/${GARAGE}_motion/config " 5 "Garage removed: an empty retained payload on its configs"
sleep 1
retained > "$OUT/retained-3.txt"
left=$(grep -c "$GARAGE" "$OUT/retained-3.txt" || true)
[ "$left" = 0 ] && pass "nothing of Garage is left on the broker" || fail "$left Garage topics left"
configs=$(grep -c '/config$' "$OUT/retained-3.txt" || true)
[ "$configs" = 19 ] && pass "19 configs left (22 less Garage's 3)" || fail "configs left: $configs"

echo "== 7. The hub vanishes" | tee -a "$RESULTS"
m=$(mark "$OUT/topics.log")
kill -9 "$DEMO"
expect "$OUT/topics.log" "$m" "camstead/status offline" 5 "kill -9 the hub: the broker publishes its last will (offline)"

echo "== 8. Secrets" | tee -a "$RESULTS"
if grep -rqF -- "$MQTT_PASS" "$OUT"/*.log; then fail "the broker password appears in a log"; else pass "the broker password appears in no log (hub, mosquitto, topics)"; fi

echo | tee -a "$RESULTS"
echo "$(grep -c "^PASS" "$RESULTS") passed, $(grep -c "^FAIL" "$RESULTS" || true) failed" | tee -a "$RESULTS"
exit "$FAILED"
