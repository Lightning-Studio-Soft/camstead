#!/usr/bin/env bash
# Matter cameras (ADR 0063), against two virtual cameras on a network of
# their own: everything runs in a private network namespace (`unshare -rn`)
# with only the loopback and one dummy link (10.77.0.1), so no packet, not
# even mDNS, reaches the home network and nothing real can be commissioned.
#
#   1. rs-matter's own camera example (`webrtc_camera`, v0.4.1, unchanged)
#      streaming the test pattern: a fresh hub finds it by its setup code
#      over mDNS and commissions it (PASE, the hub's NOC, CASE), live view
#      through the hub's console in headless Chrome (the WebRTC Transport
#      Provider cluster, camera to hub, then hub to Chrome), the camera's
#      session ended once nobody watches, no snapshot (the example has only
#      the Video feature), and the hub's fabric removed when the camera is.
#   2. camstead-matter's fake (that example ported, with Opus sound, motion
#      and a doorbell button, in "another app's" fabric already): added
#      with its QR text, live view with sound, motion and a ring as hub
#      events, removed (the other app's fabric stays).
#   3. Nothing of the codes in the hub's log.
#
# From the repo root, with an rs-matter checkout at v0.4.1:
#   nix develop .#rust -c docs/qa/2026-10-22-matter/matter_qa.sh <out> <rs-matter checkout>
set -uo pipefail
OUT=${1:?the output folder}
RSM=${2:?an rs-matter checkout, v0.4.1}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
PRIV=$ROOT/docs/qa/2026-10-22-matter/private/run
PORT=19743 UDP=19753 DEV=19783 CONTROL=19790
CAM_IP=10.77.0.1
PATTERN=$ROOT/hub/crates/camstead-cloudkeys/tests/fixtures/testsrc2_h264.annexb

if [ -z "${MATTER_QA_NETNS:-}" ]; then
  mkdir -p "$OUT" "$PRIV"
  OUT=$(cd "$OUT" && pwd)
  RSM=$(cd "$RSM" && pwd)
  # Built first, with the network; nothing is fetched inside.
  (cd "$ROOT/hub" && cargo build -q -p camstead-hub &&
    cargo build -q -p camstead-matter --features fake --example fake_matter_camera) || exit 1
  (cd "$RSM" && cargo build -q -p rs-matter-examples --bin webrtc_camera --features webrtc) || exit 1
  exec unshare -rn env MATTER_QA_NETNS=1 "$0" "$OUT" "$RSM"
fi

ip link set lo up
ip link add d0 type dummy
ip addr add "$CAM_IP/24" dev d0
ip -6 addr add fd77::1/64 dev d0
ip link set d0 up
# The cameras find their own address by a route to anywhere.
ip route add default dev d0

rm -rf "$PRIV/hub" "$PRIV/refcam" "$PRIV"/chrome-*
mkdir -p "$PRIV/refcam"
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
fails=0
check() { if [ "$1" = 0 ]; then say "ok: $2"; else say "FAILED: $2"; fails=$((fails + 1)); fi; }
add() { curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-; }
soak() { # stream seconds: headless Chrome on the hub's console; the last second's report
  local stream=$1 secs=$2 chrome tmp
  tmp=$(mktemp -d /dev/shm/csmq.XXXX)
  TMPDIR=$tmp google-chrome-stable --headless=new --no-sandbox --disable-gpu --no-first-run \
    --user-data-dir="$tmp/profile" --autoplay-policy=no-user-gesture-required \
    "http://127.0.0.1:$DEV/?soak=$stream&seconds=$secs&audio=1&camera=$cam" > "$PRIV/chrome-$stream-$(ms).log" 2>&1 &
  chrome=$!
  pids+=($chrome)
  sleep $((secs + 10))
  kill "$chrome" 2> /dev/null
  sleep 1
  rm -rf "$tmp"
  sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | sed -n 's/.*dev report report=//p' | grep '"soak"' | grep -v '"done"' |
    jq -c --arg s "$stream" --arg c "$cam" 'select(.soak == $s and .camera == $c)' | tail -1
}
start_qa_hub() {
  RUST_LOG=info,str0m=warn,camstead_matter=debug,rs_matter=warn "$ROOT/hub/target/debug/camstead-hub" \
    --data-dir "$PRIV/hub" --no-cloud --port "$PORT" --udp-port "$UDP" --dev-http "127.0.0.1:$DEV" run \
    > "$PRIV/hub.log" 2>&1 &
  pids+=($!)
  for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
  local link code
  link=$("$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hub" --port "$PORT" pair 2>/dev/null |
    grep -o 'camstead://pair?[^ ]*' | head -1)
  code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
  owner=$(hub POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | jq -r .token)
  [ -n "$owner" ] && [ "$owner" != null ] || fail "the owner couldn't pair"
}
wait_online_for() { # seconds
  for _ in $(seq 1 $(( $1 * 2 ))); do [ "$(hub GET "/v1/cameras/$cam" | jq -r .status)" = online ] && return 0; sleep 0.5; done
  return 1
}
events_of() { hub GET "/v1/events?cameraId=$cam" | jq -c '[.events[] | .kind] | unique'; }

say "the hub: $(cd "$ROOT" && git log -1 --format='%h'); rs-matter's example from $RSM"
say "the network: $(ip -br addr | tr -s ' ' | tr '\n' ';')"
start_qa_hub
say "the hub's interfaces: $(hub GET /v1/hub | jq -c '{lanAddresses}')"

say ""
say "### 1. rs-matter's own camera example (webrtc_camera, v0.4.1)"
TMPDIR=$PRIV/refcam WEBRTC_CAMERA_H264=$PATTERN WEBRTC_CAMERA_FPS=10 RUST_LOG=info \
  "$RSM/target/debug/webrtc_camera" > "$PRIV/refcam.log" 2>&1 &
ref=$!
pids+=($ref)
for _ in $(seq 1 40); do grep -q 'MT:' "$PRIV/refcam.log" && break; sleep 0.25; done
qr=$(grep -o 'MT:[0-9A-Z.-]*' "$PRIV/refcam.log" | head -1)
# The example's test commissioning data: passcode 20202021, discriminator 3840.
CODE=34970112332
say "the example announces $qr; its manual code is the spec's test device's"
start=$(ms)
c=$(jq -cn --arg c "$CODE" '{preset:"matter",host:"",username:"",password:"",matterCode:$c}' | add)
cam=$(jq -r .id <<< "$c")
if [ -z "$cam" ] || [ "$cam" = null ]; then
  say "found by its code over mDNS: no ($(jq -c .error <<< "$c")); with its address instead"
  c=$(jq -cn --arg c "$CODE" --arg h "$CAM_IP" '{preset:"matter",host:$h,username:"",password:"",matterCode:$c}' | add)
  cam=$(jq -r .id <<< "$c")
  found=1
else
  found=0
fi
[ -n "$cam" ] && [ "$cam" != null ] || fail "the example wasn't added: $c"
say "added in $(( $(ms) - start )) ms: $(jq -c '{brand, host, model, firmware, status, capabilities: {snapshot: .capabilities.snapshot, audio: .capabilities.audio, detections: .capabilities.detections}}' <<< "$c")"
check $found "found by its setup code over mDNS, on the hub's own LAN"
[ "$(jq -r .brand <<< "$c")" = matter ]
check $? "commissioned: PASE, the hub's NOC, CASE, CommissioningComplete"
grep -q "Matter fabric installed" "$PRIV/hub.log"
check $? "the hub's own fabric on its node"
wait_online_for 30
check $? "online (its events read)"
pass=$(sqlite3 "$PRIV/hub/hub.db" "select password from cameras where id = '$cam'")
[ "${pass#matter1:}" != "$pass" ] && ! grep -q "$CODE" <<< "$pass"
check $? "kept: the hub's fabric and the camera's node ID (matter1:…), never the setup code"
last=$(soak sub "${SOAK_SECS:-20}")
say "sub, the last second: $(jq -c '{second, frames, size, state}' <<< "$last")"
[ "$(jq '.frames > 50 and .state == "connected"' <<< "$last")" = true ]
check $? "live view plays: the camera's WebRTC session to the hub, the hub's to Chrome"
say "the example's log: $(grep -c 'ProvideOffer session' "$PRIV/refcam.log") offer(s), $(grep -c 'ICE+DTLS connected' "$PRIV/refcam.log") connected"
ended=0
for _ in $(seq 1 240); do grep -q "session .* ended" "$PRIV/refcam.log" && { ended=1; break; }; sleep 0.5; done
say "the example's log, its session: $(grep -o 'webrtc_camera: session [0-9]* ended[^,]*' "$PRIV/refcam.log" | tail -1)"
[ "$ended" = 1 ]
check $? "EndSession once nobody watched"
code=$(curl -ksS -o /dev/null -w '%{http_code}' "$API/v1/cameras/$cam/snapshot" -H "Authorization: Bearer $owner")
say "a snapshot: HTTP $code (the example has the Video feature only)"
before=$(ls "$PRIV/refcam/rs-matter" 2> /dev/null | wc -l)
hub DELETE "/v1/cameras/$cam" > /dev/null
sleep 3
say "the hub's log: $(sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -o "the hub's fabric left the Matter camera\|couldn't be removed[^;]*" | tail -1)"
sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -q "the hub's fabric left the Matter camera"
check $? "removed here: RemoveFabric answered OK"
say "the example's stored files before and after: $before, $(ls "$PRIV/refcam/rs-matter" 2> /dev/null | wc -l)"
kill "$ref" 2> /dev/null
sleep 1

say ""
say "### 2. camstead-matter's fake (in another app's fabric already)"
"$ROOT/hub/target/debug/examples/fake_matter_camera" --bind "$CAM_IP" --port 5540 --control "$CONTROL" > "$PRIV/fake.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 40); do curl -s -o /dev/null "http://127.0.0.1:$CONTROL/qa/state" && break; sleep 0.25; done
fake() { curl -sS -X "$1" "http://127.0.0.1:$CONTROL$2"; }
FQR=$(sed -n 's/^qr //p' "$PRIV/fake.log")
FCODE=$(sed -n 's/^manual code //p' "$PRIV/fake.log")
say "the fake: $(fake GET /qa/state | jq -c '{fabrics, windowOpen}')"
c=$(jq -cn --arg c "$FQR" --arg h "$CAM_IP" '{preset:"matter",host:$h,username:"",password:"",matterCode:$c}' | add)
cam=$(jq -r .id <<< "$c")
[ -n "$cam" ] && [ "$cam" != null ]
check $? "added with its QR code's text"
st=$(fake GET /qa/state)
say "the fake's fabrics: $(jq -c .fabrics <<< "$st")"
[ "$(jq -c .fabrics <<< "$st")" = '["Other app","Camstead"]' ]
check $? "the other app keeps its fabric; the hub's is labelled Camstead"
wait_online_for 30
check $? "online"
code=$(curl -ksS -o "$PRIV/fake-snapshot.jpg" -w '%{http_code}' "$API/v1/cameras/$cam/snapshot" -H "Authorization: Bearer $owner")
say "a snapshot: HTTP $code, $(stat -c %s "$PRIV/fake-snapshot.jpg" 2> /dev/null) bytes, $(ffprobe -v error -show_entries stream=codec_name,width,height -of csv=p=0 "$PRIV/fake-snapshot.jpg" 2> /dev/null)"
[ "$code" = 200 ] && ffprobe -v error "$PRIV/fake-snapshot.jpg" 2> /dev/null
check $? "a snapshot with CaptureSnapshot (the fake has the Snapshot feature)"
last=$(soak sub "${SOAK_SECS:-20}")
say "sub, the last second: $(jq -c '{second, frames, size, state, audio: (.audio | {packets, samples, concealed})}' <<< "$last")"
[ "$(jq '.frames > 50 and .state == "connected" and .audio.packets > 300' <<< "$last")" = true ]
check $? "live view with sound (the camera's Opus, G.711 in the hub, Opus to Chrome)"
fake POST "/qa/motion?on=1"
sleep 1.5
fake POST "/qa/motion?on=0"
fake POST /qa/ring
for _ in $(seq 1 40); do
  ev=$(events_of)
  [ "$(jq 'index("motion") != null and index("visitor") != null' <<< "$ev")" = true ] && break
  sleep 0.5
done
say "events: $ev"
[ "$(jq 'index("motion") != null and index("visitor") != null' <<< "$ev")" = true ]
check $? "motion (Zone Management) and the doorbell (a Generic Switch) as hub events"
hub DELETE "/v1/cameras/$cam" > /dev/null
for _ in $(seq 1 20); do [ "$(fake GET /qa/state | jq -c .fabrics)" = '["Other app"]' ] && break; sleep 0.5; done
st=$(fake GET /qa/state)
say "the fake after the removal: $(jq -c '{fabrics, offers, sessionsNow, sessionsEnded, framesSent, soundSent, events}' <<< "$st")"
[ "$(jq -c .fabrics <<< "$st")" = '["Other app"]' ]
check $? "removed here: the hub's fabric left; the other app's stayed"

say ""
leaked=0
for secret in "$CODE" "$FCODE" "$FQR" 20202021; do
  n=$(grep -c -F -- "$secret" "$PRIV/hub.log")
  [ "$n" = 0 ] || { say "found in the hub's log: a ${#secret}-character code, $n times"; leaked=1; }
done
[ "$leaked" = 0 ]
check $? "no setup code or passcode in the hub's log"
say ""
say "result: $fails failed"
exit "$fails"
