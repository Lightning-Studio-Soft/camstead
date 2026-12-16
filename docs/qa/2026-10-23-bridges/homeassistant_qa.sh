#!/usr/bin/env bash
# Home Assistant as a camera source (ADR 0075), end to end on this machine,
# from the repo root:
#   nix develop .#rust -c docs/qa/2026-10-23-bridges/homeassistant_qa.sh <out>
#
# A. The fake Home Assistant (camstead-homeassistant's `fake_ha`: the
#    WebSocket API with its login, states, registries, entity
#    subscriptions and WebRTC signalling as go2rtc answers, a str0m
#    test-pattern sender with an Opus tone) and a fresh hub: a wrong token
#    twice (one reaches Home Assistant), the cameras as channels, the
#    doorbell and the garden camera added, 20 s soaks with sound in
#    headless Chrome, a person and a ring as hub events, a snapshot, the
#    WebSocket dropped and back, nothing of the token in the hub's log or
#    database.
# B. A real Home Assistant (nixpkgs, home-assistant.nix here) with a
#    `generic` camera on a mediamtx test pattern (H.264 and an AAC tone)
#    and go2rtc (nixpkgs) as its WebRTC provider, in a private network
#    namespace (`unshare -rn`, a dummy link 10.79.0.1; nothing reaches the
#    LAN): onboarded, a long-lived token made over its WebSocket, a wrong
#    token once, the camera added through the hub's API, a 20 s soak with
#    sound through Home Assistant's own WebRTC, a motion sensor as an event.
#    Skipped with HA_REAL=0.
#
# Ports: fake 19700, hub 19710 (UDP 19711, console 19712); in the
# namespace: Home Assistant 19720, go2rtc 19721 (API), 19722 (RTSP), 19723
# (WebRTC), mediamtx 19724 (RTP 19726, 19727), hub 19730 (UDP 19731,
# console 19732). Never a real camera or a real Home Assistant on the LAN.
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
QA=$ROOT/docs/qa/2026-10-23-bridges
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
export CARGO_INCREMENTAL=0 CAMSTEAD_BRAND_SCAN=off

if [ -n "${HA_QA_NETNS:-}" ]; then
  exec "$QA/homeassistant_real.sh" "$OUT"
fi

PRIV=$QA/private/ha
rm -rf "$PRIV"
mkdir -p "$PRIV"
PORT=19710 UDP=19711 DEV=19712 FAKE=19700
# shellcheck source=lib.sh
. "$QA/lib.sh"
say "Home Assistant QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80) (and the working tree)"

(cd "$ROOT/hub" && cargo build -q -p camstead-hub --bin camstead-hub &&
  cargo build -q -p camstead-homeassistant --features fake --example fake_ha --example ha_token) || exit 1

if [ "${HA_FAKE:-1}" = 1 ]; then
say ""
say "### A. The fake Home Assistant"
TOKEN=qa-ha-long-lived-token-$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n')
"$ROOT/hub/target/debug/examples/fake_ha" --port "$FAKE" --token "$TOKEN" > "$PRIV/fake.log" 2>&1 &
pids+=($!)
FAKE_URL=http://127.0.0.1:$FAKE
for _ in $(seq 1 40); do curl -s -o /dev/null "$FAKE_URL/_fake/state" && break; sleep 0.25; done
state() { curl -sS "$FAKE_URL/_fake/state"; }
HUB_LOG=info,str0m=warn,camstead_homeassistant=debug start_hub
login() { jq -cn --arg h "127.0.0.1:$FAKE" --arg t "$1" --argjson extra "${2:-{\}}" '{host:$h, username:"api-key", password:$t} + $extra'; }
for try in 1 2; do
  say "a wrong token, try $try: $(add "$(login not-the-token '{"preset":"home-assistant"}')" | jq -c .error)"
done
check "a wrong token reached Home Assistant once, not twice (refused: $(state | jq .refused))" test "$(state | jq .refused)" = 1
r=$(add "$(login "$TOKEN" '{"preset":"home-assistant"}')")
say "Home Assistant's cameras: $(jq -c '.error.device | {kind, name, model, channels: [.channels[] | {channel, name, online, model, detections: .capabilities.detections}]}' <<< "$r")"
check "the preset answers choose_channel with its three cameras" test "$(jq -r '.error.code + " " + (.error.device.channels | length | tostring)' <<< "$r")" = "choose_channel 3"
door=$(add "$(login "$TOKEN" '{"brand":"homeassistant","channel":0}')")
garden=$(add "$(login "$TOKEN" '{"brand":"homeassistant","channel":1}')")
porch=$(add "$(login "$TOKEN" '{"brand":"homeassistant","channel":2}')")
c1=$(jq -r .id <<< "$door") c2=$(jq -r .id <<< "$garden")
for j in "$door" "$garden"; do
  say "added: $(jq -c '{name, brand, model, host, detections: .capabilities.detections, audio: .capabilities.audio}' <<< "$j")"
done
say "the camera without WebRTC: $(jq -c .error <<< "$porch")"
check "both added with the homeassistant driver" test "$(jq -r .brand <<< "$door")$(jq -r .brand <<< "$garden")" = homeassistanthomeassistant
check "the camera without WebRTC is refused" test "$(jq -r .error.code <<< "$porch")" = unsupported
check "the doorbell came online" wait_for 30 online "$c1"
check "the garden camera came online" wait_for 30 online "$c2"
soak_check "the doorbell (Opus from Home Assistant, A-law in the hub, Opus to Chrome)" "$c1"
soak_check "the garden camera" "$c2"
say "the fake: $(state | jq -c '{logins, offers, sessionsOpen, sessionsEnded, connected, framesSent, subscriptions}')"
check "one WebRTC session per camera (main and sub share it)" test "$(state | jq '.offers <= 4')" = true
curl -sS -X POST "$FAKE_URL/_fake/state/binary_sensor.front_door_person/on" > /dev/null
check "a person (a binary sensor of the doorbell's device) became a hub event" wait_for 10 has_kind "$c1" person
curl -sS -X POST "$FAKE_URL/_fake/state/binary_sensor.front_door_person/off" > /dev/null
curl -sS -X POST "$FAKE_URL/_fake/ring/event.front_door_ding" > /dev/null
check "the doorbell's ring (an event entity) became a visitor event" wait_for 10 has_kind "$c1" visitor
curl -sS -X POST "$FAKE_URL/_fake/state/binary_sensor.garden_motion/on" > /dev/null
check "the garden's motion sensor (named after it, no device) became a motion event" wait_for 10 has_kind "$c2" motion
check "the doorbell's events didn't reach the garden" sh -c "! curl -ksS '$API/v1/events?cameraId=$c2' -H 'Authorization: Bearer $owner' | jq -r '.events[].kind' | grep -qx -e person -e visitor"
http=$(curl -ksS -o "$PRIV/snapshot.jpg" -w '%{http_code}' "$API/v1/cameras/$c1/snapshot?stream=main" -H "Authorization: Bearer $owner")
check "a snapshot through camera_proxy (HTTP $http)" sh -c "[ $http = 200 ] && curl -sS '$FAKE_URL/_fake/state' | jq -e '.snapshots >= 1' > /dev/null"
before=$(state | jq .logins)
curl -sS -X POST "$FAKE_URL/_fake/drop" > /dev/null
check "the WebSocket dropped: the hub logged in again" wait_for 30 sh -c "[ \$(curl -sS '$FAKE_URL/_fake/state' | jq .logins) -gt $before ]"
curl -sS -X POST "$FAKE_URL/_fake/state/binary_sensor.front_door_motion/on" > /dev/null
check "events after the reconnect" wait_for 15 has_kind "$c1" motion
check "still one refused login" test "$(state | jq .refused)" = 1
no_leaks "the fake" "$TOKEN" not-the-token 0f1e2d3c4b5a6978
kill "${pids[@]}" 2> /dev/null
pids=()
sleep 1
fi

if [ "${HA_REAL:-1}" = 1 ]; then
  say ""
  say "### B. A real Home Assistant with go2rtc, in a private network namespace"
  # Built first, with the network; nothing is fetched inside.
  HASS=$(nix build --impure --no-link --print-out-paths -f "$QA/home-assistant.nix" 2> "$PRIV/hass-build.log")/bin/hass-qa
  GO2RTC=$(nix build --no-link --print-out-paths nixpkgs#go2rtc 2>> "$PRIV/hass-build.log")/bin/go2rtc
  MEDIAMTX=$(nix build --no-link --print-out-paths nixpkgs#mediamtx 2>> "$PRIV/hass-build.log")/bin/mediamtx
  if [ ! -x "$HASS" ] || [ ! -x "$GO2RTC" ] || [ ! -x "$MEDIAMTX" ]; then
    say "FAIL  Home Assistant, go2rtc or mediamtx didn't build: $(tail -3 "$PRIV/hass-build.log")"
    fails=$((fails + 1))
  else
    HASS=$HASS GO2RTC=$GO2RTC MEDIAMTX=$MEDIAMTX unshare -rn env HA_QA_NETNS=1 "$0" "$OUT"
    fails=$((fails + $(cat "$OUT/real.fails" 2> /dev/null || echo 1)))
  fi
fi

say ""
say "Home Assistant QA: $fails failed"
exit $((fails > 0))
