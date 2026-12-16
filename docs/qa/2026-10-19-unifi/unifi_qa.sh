#!/usr/bin/env bash
# The UniFi Protect driver end to end on this machine (ADR 0056, README
# here), from the repo root in `nix develop .#rust`:
#   docs/qa/2026-10-19-unifi/unifi_qa.sh <out dir>
#
# No console: the fake Protect console from camstead-unifi's tests (the
# official Integration API behind X-API-KEY, HTTPS with a certificate made
# for the run, its events and devices WebSockets; examples/fake_protect.rs)
# has a G4 Bullet ("Driveway") and a G4 Doorbell Pro ("Front door"). The
# links it hands out name another address (192.0.2.10, as a console on
# several networks does); the hub must play them at the console's address,
# as plain RTSP on 7447, where mediamtx serves a test pattern at each alias.
#
# A fresh hub: a wrong API key twice (one reaches the console), the catalog
# preset (`unifi-protect`) answers the console's cameras to choose from,
# both added as the app does (brand `unifi`, each channel), live frames at
# a headless WebRTC client (the hub's live_probe, str0m) for both and in
# headless Chrome for the first, a person on the events socket, a doorbell
# ring, a snapshot, the sockets dropped and opened again, the doorbell
# leaving Protect and coming back, and no key or alias in the hub's log or
# database. Never the test camera, never a siren, never discovery.
# Ports: console 18700, RTSP 7447 (RTP 18704/18705), talk 18706, hub 18710
# (UDP 18711, console 18712). Results in <out>/results.txt.
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(git rev-parse --show-toplevel)
QA=$ROOT/docs/qa/2026-10-19-unifi
PRIV=$QA/private/run
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
CONSOLE_PORT=18700 RTSP=7447 PORT=18710 UDP=18711 DEV=18712
KEY=qa-protect-api-key-0001
CONSOLE=https://127.0.0.1:$CONSOLE_PORT
API=https://127.0.0.1:$PORT
BULLET=66f0a1b2c3d4e5f6a7b8c901
DOOR=66f0a1b2c3d4e5f6a7b8c902
ALIASES=(QaDrivewayHigh01 QaDrivewayMed001 QaDoorHigh000001 QaDoorMedium0001)
export CARGO_INCREMENTAL=0 CAMSTEAD_BRAND_SCAN=off
pids=()
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done; }
trap cleanup EXIT
: > "$OUT/results.txt"
say() { printf '%s\n' "$*" | tee -a "$OUT/results.txt"; }
fails=0
check() { # check <name> <condition…>
  local name=$1; shift
  if "$@"; then say "PASS  $name"; else say "FAIL  $name"; fails=$((fails + 1)); fi
}
log() { sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log"; }
hub() { # method path [json]: as the owner
  curl -ksS -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" -H 'content-type: application/json' ${3:+-d "$3"}
}
state() { curl -ksS "$CONSOLE/_fake/state"; }
event() { curl -ksS -X POST "$CONSOLE/_fake/event" --data-binary "$1" > /dev/null; }
wait_for() { # wait_for <seconds> <command…>
  local until=$((SECONDS + $1)); shift
  while ((SECONDS < until)); do "$@" && return 0; sleep 0.5; done
  return 1
}
online() { hub GET "/v1/cameras/$1" | jq -e '.status == "online"' > /dev/null; }
if ss -ltn | grep -q ":$RTSP\b"; then
  echo "port $RTSP is taken (another mediamtx?): stop it first" >&2
  exit 1
fi
say "UniFi Protect QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80) (and the working tree)"

# 1. The picture: mediamtx on Protect's plain RTSP port, one test pattern
#    (H.264 640x360, 10 fps, a keyframe a second) at each alias.
printf 'logLevel: warn\nrtspAddress: :%s\nrtpAddress: :18704\nrtcpAddress: :18705\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\napi: no\nmetrics: no\npprof: no\nplayback: no\npaths:\n  all_others:\n' "$RTSP" > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 4
tee_out=
for a in "${ALIASES[@]}"; do tee_out+="[f=rtsp]rtsp://127.0.0.1:$RTSP/$a|"; done
ffmpeg -nostdin -loglevel error -re -f lavfi -i testsrc2=size=640x360:rate=10 -c:v libx264 -preset ultrafast -tune zerolatency \
  -g 10 -keyint_min 10 -sc_threshold 0 -pix_fmt yuv420p -map 0:v -f tee "${tee_out%|}" > "$PRIV/ffmpeg.log" 2>&1 &
pids+=($!)
ffmpeg -nostdin -loglevel error -f lavfi -i testsrc2=size=640x360 -frames:v 1 -y "$PRIV/snap.jpg"

# 2. The fake console and a fresh hub.
cd "$ROOT/hub" || exit 1
cargo build -q -p camstead-hub --bin camstead-hub --example live_probe || exit 1
cargo build -q -p camstead-unifi --example fake_protect || exit 1
target/debug/examples/fake_protect --port "$CONSOLE_PORT" --key "$KEY" --snapshot "$PRIV/snap.jpg" --talk-port 18706 > "$PRIV/console.log" 2>&1 &
pids+=($!)
RUST_LOG=info,str0m=warn,camstead_unifi=debug target/debug/camstead-hub --data-dir "$PRIV/hub" --no-cloud \
  --port "$PORT" --udp-port "$UDP" --dev-http "127.0.0.1:$DEV" run > "$PRIV/hub.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
link=$(target/debug/camstead-hub --data-dir "$PRIV/hub" --port "$PORT" pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
pcode=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(hub POST /v1/pair "{\"code\":\"$pcode\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | jq -r .token)
check "the owner paired" test -n "$owner" -a "$owner" != null
hub PUT /v1/storage/target '{"target":{"kind":"hub"},"retentionDays":30,"hubDays":2,"whenFull":"delete_oldest","keepFreePercent":1}' > /dev/null
check "the console is up (its certificate: $(grep -o 'certificate [0-9a-f]*' "$PRIV/console.log" | cut -c13-28)…)" \
  sh -c "curl -ksS '$CONSOLE/_fake/state' | jq -e '.requests == 0' > /dev/null"

# 3. A wrong key, twice: one reaches the console, the second is held.
login() { # login <key> [extra json]: the app's request for the UniFi preset
  printf '{"host":"127.0.0.1:%s","username":"api-key","password":"%s"%s}' "$CONSOLE_PORT" "$1" "${2:+,$2}"
}
for try in 1 2; do
  r=$(hub POST /v1/cameras "$(login not-the-key '"preset":"unifi-protect"')")
  say "wrong key, try $try: $(echo "$r" | jq -c .error)"
done
check "a wrong key reached the console once, not twice (refused: $(state | jq .refused))" test "$(state | jq .refused)" = 1

# 4. The preset with the right key: the console's cameras, to choose.
r=$(hub POST /v1/cameras "$(login "$KEY" '"preset":"unifi-protect"')")
say "the console's cameras: $(echo "$r" | jq -c '.error.device | {kind, name, model, channels: [.channels[] | {channel, name, online, model, detections: .capabilities.detections, talk: .capabilities.talk}]}')"
check "the preset answers choose_channel with two cameras" test "$(echo "$r" | jq -r '.error.code + " " + (.error.device.channels | length | tostring)')" = "choose_channel 2"

# 5. Both added as the app does: brand unifi, each listed channel.
cam=$(hub POST /v1/cameras "$(login "$KEY" '"brand":"unifi","channel":0')")
door=$(hub POST /v1/cameras "$(login "$KEY" '"brand":"unifi","channel":1')")
c1=$(echo "$cam" | jq -r .id) c2=$(echo "$door" | jq -r .id)
for j in "$cam" "$door"; do
  say "added: $(echo "$j" | jq -c '{name, brand, model, host, streams: [.streams[] | {id, codec, width, height}], detections: .capabilities.detections, talk: .capabilities.talk, audio: .capabilities.audio}')"
done
check "both added with the unifi driver" test "$(echo "$cam" | jq -r .brand)$(echo "$door" | jq -r .brand)" = unifiunifi
say "RTSP streams turned on in Protect: $(state | jq -c '.streamsMade')"
check "the console turned on the RTSP streams they lacked, once" \
  test "$(state | jq -c '.streamsMade')" = "[[\"$BULLET\",[\"high\",\"medium\"]],[\"$DOOR\",[\"medium\"]]]"
check "the listing now says both are added" sh -c "curl -ksS -X POST '$API/v1/cameras' -H 'Authorization: Bearer $owner' -H 'content-type: application/json' -d '$(login "$KEY" '"preset":"unifi-protect"')' | jq -e '[.error.device.channels[].added] == [true, true]' > /dev/null"
check "the Driveway came online" wait_for 30 online "$c1"
check "the Front door came online" wait_for 30 online "$c2"
check "one events socket and one devices socket for both" wait_for 10 sh -c "curl -ksS '$CONSOLE/_fake/state' | jq -e '.liveEvents == 1 and .liveDevices == 1' > /dev/null"

# 6. Live frames: the hub's headless WebRTC client on each, and Chrome.
for c in "$c1" "$c2"; do
  out=$(target/debug/examples/live_probe "$API" "$owner" "$c" sub 6 both 2>&1 | tail -2 | tr '\n' ' ')
  say "live_probe $c: $out"
  frames=$(printf '%s' "$out" | sed -n 's/.*received [A-Za-z0-9]*: \([0-9]*\) frames.*/\1/p')
  check "live frames reached the headless WebRTC client (${frames:-0})" test "${frames:-0}" -gt 20
done
CHROME_TMP=$(mktemp -d /dev/shm/cs-unifi-qa.XXXX)
TMPDIR=$CHROME_TMP google-chrome-stable --headless=new --disable-gpu --no-first-run --user-data-dir="$CHROME_TMP/chrome" \
  --autoplay-policy=no-user-gesture-required "http://127.0.0.1:$DEV/?soak=sub&seconds=10" > "$PRIV/chrome.log" 2>&1 &
chrome=$!
pids+=($chrome)
for _ in $(seq 1 60); do log | grep -q '"soak":"sub"[^}]*"done":true' && break; sleep 1; done
kill "$chrome" 2>/dev/null
sleep 1; rm -rf "$CHROME_TMP" 2>/dev/null
last=$(log | grep -o 'report={"soak":"sub"[^}]*"second":[^}]*}' | tail -1)
say "live (headless Chrome, WebRTC): ${last:-no report}"
frames=$(printf '%s' "${last#report=}" | jq -r '.frames // 0' 2>/dev/null || echo 0)
check "Chrome decoded live frames ($frames)" test "${frames:-0}" -gt 40

# 7. A person on the Driveway (Protect's smart detection lifecycle), and
#    the doorbell's ring.
kinds() { hub GET "/v1/events?cameraId=$1" | jq -r '[.events[].kind] | sort | unique | join(",")'; }
has_kind() { kinds "$1" | tr ',' '\n' | grep -qx "$2"; }
event "{\"type\":\"add\",\"item\":{\"id\":\"qa-e1\",\"modelKey\":\"event\",\"type\":\"smartDetectZone\",\"start\":1760000000000,\"device\":\"$BULLET\",\"smartDetectTypes\":[\"person\"]}}"
sleep 3
event '{"type":"update","item":{"id":"qa-e1","modelKey":"event","end":1760000003000}}'
check "a person on the events socket became a hub event" wait_for 10 has_kind "$c1" person
event "{\"type\":\"add\",\"item\":{\"id\":\"qa-r1\",\"modelKey\":\"event\",\"type\":\"ring\",\"start\":1760000010000,\"end\":1760000010500,\"device\":\"$DOOR\"}}"
check "the doorbell's ring became a visitor event" wait_for 10 has_kind "$c2" visitor
check "the ring didn't reach the Driveway" sh -c "! curl -ksS '$API/v1/events?cameraId=$c1' -H 'Authorization: Bearer $owner' | jq -r '.events[].kind' | grep -qx visitor"
say "events: $(hub GET "/v1/events" | jq -c '[.events[] | {camera: .cameraId[0:8], kind, startedAt, endedAt}] | .[:4]')"

# 8. A snapshot through the hub, from the console's API.
http=$(curl -ksS -o "$PRIV/snapshot.jpg" -w '%{http_code} %{content_type} %{size_download}' "$API/v1/cameras/$c1/snapshot?stream=main" -H "Authorization: Bearer $owner")
say "snapshot: $http ($(file -b "$PRIV/snapshot.jpg" | cut -d, -f1))"
check "the snapshot is the console's JPEG" sh -c "file -b '$PRIV/snapshot.jpg' | grep -q JPEG && curl -ksS '$CONSOLE/_fake/state' | jq -e '.snapshots | length >= 1' > /dev/null"

# 9. The console drops its sockets: the hub subscribes again, events go on.
curl -ksS -X POST "$CONSOLE/_fake/drop" > /dev/null
check "the hub opened the sockets again" wait_for 20 sh -c "curl -ksS '$CONSOLE/_fake/state' | jq -e '.eventOpens >= 2 and .liveEvents == 1' > /dev/null"
count() { hub GET "/v1/events?cameraId=$1" | jq "[.events[] | select(.kind == \"$2\")] | length"; }
before=$(count "$c1" person)
event "{\"type\":\"add\",\"item\":{\"id\":\"qa-e2\",\"modelKey\":\"event\",\"type\":\"smartDetectZone\",\"start\":1760000020000,\"device\":\"$BULLET\",\"smartDetectTypes\":[\"person\"]}}"
sleep 2
event '{"type":"update","item":{"id":"qa-e2","modelKey":"event","end":1760000022000}}'
more() { (($(count "$c1" person) > before)); }
check "a person after the reconnect is an event too" wait_for 10 more

# 10. The doorbell leaves Protect, then comes back.
curl -ksS -X POST "$CONSOLE/_fake/state/$DOOR/DISCONNECTED" > /dev/null
check "the hub heard the doorbell left" wait_for 10 sh -c "sed 's/\x1b\[[0-9;]*m//g' '$PRIV/hub.log' | grep -q 'Protect: the camera left'"
curl -ksS -X POST "$CONSOLE/_fake/state/$DOOR/CONNECTED" > /dev/null
before=$(count "$c2" visitor)
sleep 3
ring_again() {
  event "{\"type\":\"add\",\"item\":{\"id\":\"qa-r$RANDOM\",\"modelKey\":\"event\",\"type\":\"ring\",\"start\":1760000040000,\"device\":\"$DOOR\"}}"
  sleep 1
  (($(count "$c2" visitor) > before))
}
check "back in Protect, its ring is an event again" wait_for 40 ring_again

# 11. What the console and the hub kept.
s=$(state)
say "the console: $(echo "$s" | jq -c '{refused, requests, tooMany, eventOpens, deviceOpens, liveEvents, liveDevices, drops}')"
check "still one refused key, and no 429" test "$(echo "$s" | jq -c '[.refused, .tooMany]')" = "[1,0]"
leaks() { log | grep -c -e "$KEY" -e not-the-key $(printf -- ' -e %s' "${ALIASES[@]}"); }
check "no API key or RTSP alias in the hub log ($(leaks) lines)" test "$(leaks)" = 0
sqlite3 "$PRIV/hub/hub.db" "select info_json from cameras" > "$PRIV/info_json.txt" 2>/dev/null
no_secrets() { test -s "$PRIV/info_json.txt" && ! grep -q -e "$KEY" $(printf -- ' -e %s' "${ALIASES[@]}") "$PRIV/info_json.txt"; }
check "the database keeps no alias and no key in the cameras' details" no_secrets
log | grep -E "UniFi|Protect|unifi" | grep -vE "DEBUG" | sed -E 's/^\S+\s+//' | head -14 | tee -a "$OUT/results.txt"
say "-- $fails failed"
exit $((fails > 0))
