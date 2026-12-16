#!/usr/bin/env bash
# Part B of homeassistant_qa.sh (README here), run by it inside a private
# network namespace (`unshare -rn`) with HASS, GO2RTC and MEDIAMTX built:
# a real Home Assistant (nixpkgs) with a `generic` camera on a mediamtx test
# pattern and go2rtc as its WebRTC provider, and a fresh hub adding that
# camera. Results in <out>/real.txt; the failures' count in <out>/real.fails.
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
QA=$ROOT/docs/qa/2026-10-23-bridges
PRIV=$QA/private/ha-real
rm -rf "$PRIV"
mkdir -p "$PRIV/ha" "$PRIV/mediamtx"
IP=10.79.0.1
HA_PORT=19720 G2_API=19721 G2_RTSP=19722 G2_WEBRTC=19723 RTSP=19724
PORT=19730 UDP=19731 DEV=19732
HA=http://$IP:$HA_PORT
ip link set lo up
ip link add d0 type dummy
ip addr add "$IP/24" dev d0
ip link set d0 up
# No default route: a lookup (Home Assistant names who failed a login)
# fails at once instead of waiting for a DNS server it can't reach.
export TMPDIR=$PRIV CHROME_FLAGS=--no-sandbox
cp /dev/null "$OUT/real.txt"
OUT_TXT=$OUT/real.txt
# lib.sh writes qa.txt; part B keeps its own.
mkdir -p "$PRIV/out"
REAL_OUT=$OUT
OUT=$PRIV/out
# shellcheck source=lib.sh
. "$QA/lib.sh"
say() { printf '%s\n' "$*" | tee -a "$OUT_TXT"; }
finish() { echo "$fails" > "$REAL_OUT/real.fails"; cleanup; }
trap finish EXIT

say "Home Assistant QA, part B, $(date -u +%FT%TZ): $("$HASS" --version 2> /dev/null), go2rtc $("$GO2RTC" -version 2> /dev/null | head -1), the network: $(ip -br addr | tr -s ' ' | tr '\n' ';')"

# 1. The camera: mediamtx and a test pattern with an AAC tone.
printf 'logLevel: warn\nrtspAddress: %s:%s\nrtpAddress: :19726\nrtcpAddress: :19727\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\napi: no\nmetrics: no\npprof: no\nplayback: no\npaths:\n  all_others:\n' "$IP" "$RTSP" > "$PRIV/mediamtx/mediamtx.yml"
(cd "$PRIV/mediamtx" && exec "$MEDIAMTX" mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 2
ffmpeg -nostdin -loglevel error -re -f lavfi -i testsrc2=size=640x360:rate=10 -f lavfi -i sine=frequency=600:sample_rate=16000 \
  -c:v libx264 -preset ultrafast -tune zerolatency -g 10 -keyint_min 10 -sc_threshold 0 -pix_fmt yuv420p \
  -c:a aac -b:a 32k -ar 16000 -ac 1 -f rtsp "rtsp://$IP:$RTSP/cam" > "$PRIV/ffmpeg.log" 2>&1 &
pids+=($!)
sleep 2

# 2. go2rtc, Home Assistant's WebRTC provider (Home Assistant starts its own
#    only in a container).
cat > "$PRIV/go2rtc.yaml" << EOF
api:
  listen: "$IP:$G2_API"
rtsp:
  # go2rtc's ffmpeg sources come back through its own RTSP on 127.0.0.1.
  listen: ":$G2_RTSP"
webrtc:
  listen: ":$G2_WEBRTC"
  candidates:
    - $IP:$G2_WEBRTC
ffmpeg:
  bin: $(command -v ffmpeg)
log:
  level: info
EOF
"$GO2RTC" -config "$PRIV/go2rtc.yaml" > "$PRIV/go2rtc.log" 2>&1 &
pids+=($!)

# 3. Home Assistant: onboarded, a generic camera on the pattern.
cat > "$PRIV/ha/configuration.yaml" << EOF
homeassistant:
  name: QA Home
  unit_system: metric
  time_zone: UTC
  latitude: 0
  longitude: 0
  elevation: 0
http:
  server_host: $IP
  server_port: $HA_PORT
api:
config:
onboarding:
frontend:
stream:
go2rtc:
  url: http://$IP:$G2_API/
logger:
  default: warning
  logs:
    homeassistant.components.go2rtc: info
    homeassistant.components.http.ban: info
EOF
"$HASS" -c "$PRIV/ha" --skip-pip >> "$PRIV/home-assistant.log" 2>&1 &
pids+=($!)
for _ in $(seq 240); do
  [ "$(curl -s -o /dev/null -w '%{http_code}' "$HA/api/onboarding")" = 200 ] && break
  sleep 0.5
done
HA_PASS="qa-$(od -An -N8 -tx1 /dev/urandom | tr -d ' \n')"
code=$(curl -sf -X POST "$HA/api/onboarding/users" -H 'content-type: application/json' \
  -d "{\"client_id\":\"$HA/\",\"name\":\"QA\",\"username\":\"qa\",\"password\":\"$HA_PASS\",\"language\":\"en\"}" | jq -r .auth_code)
SHORT=$(curl -sf -X POST "$HA/auth/token" -d "grant_type=authorization_code&code=$code&client_id=$HA/" | jq -r .access_token)
[ -n "$SHORT" ] && [ "$SHORT" != null ] || fail "Home Assistant wasn't onboarded: $(tail -5 "$PRIV/home-assistant.log")"
api() { curl -sf -H "authorization: Bearer $SHORT" -H 'content-type: application/json' "$@"; }
flow=$(api -X POST "$HA/api/config/config_entries/flow" -d '{"handler":"generic"}' | jq -r .flow_id)
step=$(api -X POST "$HA/api/config/config_entries/flow/$flow" \
  -d "{\"stream_source\":\"rtsp://$IP:$RTSP/cam\",\"advanced\":{\"framerate\":2,\"verify_ssl\":false,\"rtsp_transport\":\"tcp\"}}")
say "the generic camera's flow: $(jq -c '{type, step_id, errors}' <<< "$step")"
if [ "$(jq -r .step_id <<< "$step")" = user_confirm ]; then
  step=$(api -X POST "$HA/api/config/config_entries/flow/$flow" -d '{"confirmed_ok":true}')
fi
say "the generic camera: $(jq -c '{type, title}' <<< "$step")"
check "Home Assistant has a generic camera on the test pattern" test "$(jq -r .type <<< "$step")" = create_entry
sleep 3
CAMERA=$(api "$HA/api/states" | jq -r '[.[] | select(.entity_id | startswith("camera."))][0].entity_id')
say "its entity: $CAMERA"
# A motion sensor named after the camera (no device: the hub goes by its name).
MOTION=binary_sensor.${CAMERA#camera.}_motion
api -X POST "$HA/api/states/$MOTION" -d '{"state":"off","attributes":{"device_class":"motion","friendly_name":"QA motion"}}' > /dev/null
(cd "$ROOT/hub" && HA_TOKEN=$SHORT target/debug/examples/ha_token "ws://$IP:$HA_PORT") > "$PRIV/llat" 2> "$PRIV/llat.log"
LLAT=$(cat "$PRIV/llat")
check "a long-lived token made over its WebSocket" test -n "$LLAT"

# 4. A fresh hub, in the namespace too.
HUB_LOG=info,str0m=warn,camstead_homeassistant=debug start_hub
login() { jq -cn --arg h "$IP:$HA_PORT" --arg t "$1" --argjson extra "$2" '{host:$h, username:"api-key", password:$t} + $extra'; }
r=$(add "$(login not-the-token '{"preset":"home-assistant"}')")
say "a wrong token: $(jq -c .error <<< "$r")"
check "a wrong token is refused" test "$(jq -r .error.code <<< "$r")" = camera_auth_failed
r=$(add "$(login not-the-token '{"preset":"home-assistant"}')")
# Home Assistant logs a failed WebSocket login only if the client stays
# while it looks the address up; the hub closes at once. So: the hub's
# own count of what it sent.
sent=$(log | grep -c 'Home Assistant refused the access token')
say "the second try: $(jq -c .error <<< "$r")"
check "the wrong token was sent once, not twice ($sent)" test "$sent" = 1
r=$(add "$(login "$LLAT" '{"preset":"home-assistant"}')")
say "Home Assistant's cameras: $(jq -c '.error.device | {kind, name, model, channels: [.channels[] | {channel, name, online, model, detections: .capabilities.detections}]}' <<< "$r")"
check "its camera listed, with WebRTC" test "$(jq -r '.error.device.channels[0].online' <<< "$r")" = true
c=$(add "$(login "$LLAT" '{"brand":"homeassistant","channel":0}')")
cam=$(jq -r .id <<< "$c")
say "added: $(jq -c '{name, brand, model, host, detections: .capabilities.detections, error}' <<< "$c")"
check "the camera came online through Home Assistant's WebRTC" wait_for 60 online "$cam"
soak_check "a real Home Assistant's camera (go2rtc: H.264 passed through, AAC as Opus)" "$cam"
say "go2rtc: $(grep -c -i 'webrtc' "$PRIV/go2rtc.log") WebRTC lines; streams: $(curl -s "http://$IP:$G2_API/api/streams" | jq -c 'keys')"
api -X POST "$HA/api/states/$MOTION" -d '{"state":"on","attributes":{"device_class":"motion","friendly_name":"QA motion"}}' > /dev/null
check "a motion sensor named after the camera became a hub event" wait_for 15 has_kind "$cam" motion
api -X POST "$HA/api/states/$MOTION" -d '{"state":"off","attributes":{"device_class":"motion","friendly_name":"QA motion"}}' > /dev/null
http=$(curl -ksS -o "$PRIV/snapshot.jpg" -w '%{http_code}' "$API/v1/cameras/$cam/snapshot?stream=main" -H "Authorization: Bearer $owner")
check "a snapshot through Home Assistant's camera_proxy (HTTP $http, $(file -b "$PRIV/snapshot.jpg" | cut -d, -f1))" sh -c "[ $http = 200 ] && file -b '$PRIV/snapshot.jpg' | grep -q JPEG"
no_leaks "a real Home Assistant" "$LLAT" "$SHORT" not-the-token "$HA_PASS"
say "part B: $fails failed"
