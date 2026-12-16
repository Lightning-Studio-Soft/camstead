#!/usr/bin/env bash
# Arlo through its cloud (ADR 0065), against the fake Arlo cloud
# (`camstead-arlo`'s `fake_arlo`: the sign-in with its code and the trusted
# browser, a SmartHub with two cameras and a doorbell on Wi-Fi alone, the
# MQTT broker over WebSocket, startStream and an RTSPS media server with a
# test pattern and a tone behind the fake's own authority). No real Arlo
# account, no real device, no siren. A fresh hub built with `qa`
# (--no-cloud) pointed at the fake with CAMSTEAD_QA_ARLO_CLOUD, its
# authority (CAMSTEAD_QA_ARLO_CA) and domain, then:
#   1. sign in through POST /v1/cameras: Arlo's code asked for, a wrong
#      code refused, the account's cameras listed (a base station's two
#      and the doorbell);
#   2. the base station's first camera added; the password is kept only as
#      the camera's (sealed) login, never in the clear, and one code for
#      the whole add;
#   3. live view refused before the owner's yes (the API's 409 and a
#      headless Chrome soak on the hub's console that gets no frame; the
#      fake was asked for no stream);
#   4. "Not now", then on: 20 s soaks of sub and main with sound;
#   5. Arlo's stream stopped soon after the soak;
#   6. motion with a person (through the base station's subscription), and
#      the doorbell added and pressed, as hub events;
#   7. the session dropped by Arlo and renewed with the trusted browser (the
#      newest login stored), signed out in Arlo's app (auth_failed), and
#      signed in again with a new code;
#   8. nothing secret in the hub's log, nor in the clear in its database.
# From the repo root:
#   nix develop .#rust -c docs/qa/2026-10-22-arlo-blink/arlo_qa.sh <out>
set -uo pipefail
OUT=${1:?the output folder}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
PRIV=$ROOT/docs/qa/2026-10-22-arlo-blink/private/arlo
PORT=19243 UDP=19253 DEV=19283 ARLO=19210 MEDIA=19211
mkdir -p "$OUT" "$PRIV"
rm -rf "$PRIV/hub"
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
fails=0
check() { if [ "$1" = 0 ]; then say "ok: $2"; else say "FAILED: $2"; fails=$((fails + 1)); fi; }
# The fake account's made-up login (camstead_arlo::fake::Options).
EMAIL=owner@example.com PASS=Fake-arlo-pass-1 CODE=246810 CAMERA=FAKECAM0001 DOORBELL=FAKEDB0001
FAKE=http://127.0.0.1:$ARLO
fake() { curl -sS -X "$1" "$FAKE$2"; }

add() { # json body
  curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-
}
soak() { # stream seconds: headless Chrome on the hub's console; prints the last second's report
  local stream=$1 secs=$2 chrome
  google-chrome-stable --headless=new --disable-gpu --no-first-run --user-data-dir="$PRIV/chrome-$stream-$(ms)" \
    --autoplay-policy=no-user-gesture-required \
    "http://127.0.0.1:$DEV/?soak=$stream&seconds=$secs&audio=1&camera=$cam" > "$PRIV/chrome-$stream.log" 2>&1 &
  chrome=$!
  pids+=($chrome)
  sleep $((secs + 10))
  kill "$chrome" 2> /dev/null
  sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | sed -n 's/.*dev report report=//p' | grep '"soak"' | grep -v '"done"' |
    jq -c --arg s "$stream" --arg c "$cam" 'select(.soak == $s and .camera == $c)' | tail -1
}
start_qa_hub() { # lib.sh's start_hub, on the QA build already made
  RUST_LOG=info,str0m=warn "$ROOT/hub/target/debug/camstead-hub" \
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
stored_login_hash() { sqlite3 "$PRIV/hub/hub.db" "select password from cameras where id = '$cam'" | sha256sum | cut -c1-12; }
events_kinds() { hub GET "/v1/events?cameraId=$1" | jq -c '[.events[] | .kind] | unique'; }

(cd "$ROOT/hub" && cargo build -q -p camstead-arlo --features fake --example fake_arlo) || exit 1
# A QA build of the hub: it takes Arlo's address from the environment
# (never a release build).
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --features qa) || exit 1
"$ROOT/hub/target/debug/examples/fake_arlo" --port "$ARLO" --media-port "$MEDIA" --ca-out "$PRIV/fake-ca.pem" > "$PRIV/fake.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 40); do curl -s -o /dev/null "$FAKE/_fake/state" && break; sleep 0.25; done
export CAMSTEAD_QA_ARLO_CLOUD=$FAKE/ CAMSTEAD_QA_ARLO_CA=$PRIV/fake-ca.pem CAMSTEAD_QA_ARLO_DOMAIN=arlo.test
start_qa_hub
say "the hub: $(cd "$ROOT" && git log -1 --format='%h'); the fake Arlo cloud on $FAKE, its media server on $MEDIA"

say ""
say "### 1. sign in"
r=$(jq -cn --arg e "$EMAIL" --arg p "$PASS" '{preset:"arlo",host:"",username:$e,password:$p}' | add)
say "email and password: $(jq -c .error <<< "$r" | sed "s/$PASS//g")"
[ "$(jq -r .error.code <<< "$r")" = maker_code_needed ] && [ "$(jq -r .error.details.sentTo <<< "$r")" = "***00" ]
check $? "Arlo asked for its code (sent by text to ***00)"
r=$(jq -cn --arg e "$EMAIL" --arg p "$PASS" '{preset:"arlo",host:"",username:$e,password:$p,makerCode:"000000"}' | add)
[ "$(jq -r .error.code <<< "$r")" = maker_code_wrong ]
check $? "a wrong code: maker_code_wrong"
r=$(jq -cn --arg e "$EMAIL" --arg p "$PASS" --arg c "$CODE" '{preset:"arlo",host:"",username:$e,password:$p,makerCode:$c}' | add)
say "with the code: $(jq -c '.error | {code, device: {kind: .device.kind, name: .device.name, channels: [.device.channels[] | {channel, name, model, online}]}}' <<< "$r")"
[ "$(jq -r .error.device.kind <<< "$r")" = account ] && [ "$(jq '.error.device.channels | length' <<< "$r")" = 3 ] &&
  [ "$(jq -r '.error.device.channels[0].model' <<< "$r")" = "Pro 3, Home Base" ]
check $? "the account's cameras to choose: the base station's two and the doorbell"

say ""
say "### 2. the base station's camera"
start=$(ms)
c=$(jq -cn --arg e "$EMAIL" --arg p "$PASS" '{brand:"arlo",host:"",username:$e,password:$p,channel:0,name:"Back Yard"}' | add)
cam=$(jq -r .id <<< "$c")
[ -n "$cam" ] && [ "$cam" != null ] || fail "the camera wasn't added: $c"
yard=$cam
say "added in $(( $(ms) - start )) ms: $(jq -c '{brand, model, host, status, cloudVideo, capabilities: {cloudVideo: .capabilities.cloudVideo, detections: .capabilities.detections, battery: .capabilities.battery, audio: .capabilities.audio}}' <<< "$c")"
[ "$(jq -r .cloudVideo <<< "$c")" = ask ]
check $? "video through Arlo: not asked yet (ask)"
stored=$(sqlite3 "$PRIV/hub/hub.db" "select count(*) from cameras where id = '$cam' and password = '$PASS'")
[ "$stored" = 0 ] && [ "$(fake GET /_fake/state | jq .codesSent)" = 1 ] && [ "$(fake GET /_fake/state | jq .trustCookies)" = 1 ]
check $? "the password is kept only inside the camera's login (with the trusted browser), one code for the whole add"
wait_online
code=$(curl -ksS -o "$PRIV/snapshot.jpg" -w '%{http_code}' "$API/v1/cameras/$cam/snapshot" -H "Authorization: Bearer $owner")
[ "$code" = 200 ] && [ "$(fake GET /_fake/state | jq .pictures)" -ge 1 ]
check $? "a snapshot: Arlo's last picture (HTTP $code), nothing woken"

say ""
say "### 3. no video before the owner says"
r=$(hub POST "/v1/cameras/$cam/live" '{"stream":"sub","sdp":"v=0"}')
[ "$(jq -r .error.code <<< "$r")" = cloud_video_off ]
check $? "live view: 409 cloud_video_off"
last=$(soak sub 8)
say "a soak on the console meanwhile, the last second: $(jq -c '{second, frames, state}' <<< "$last")"
[ "$(jq '(.frames // 0) == 0' <<< "$last")" = true ]
check $? "the console's viewer got no frame"
st=$(fake GET /_fake/state)
say "the fake cloud: $(jq -c '{streamsStarted, plays}' <<< "$st")"
[ "$(jq '.streamsStarted == 0 and .plays == 0' <<< "$st")" = true ]
check $? "no stream asked of Arlo"

say ""
say "### 4. Not now, then on"
r=$(hub PUT "/v1/cameras/$cam/cloud-video" '{"on":false}')
[ "$(jq -r .cloudVideo <<< "$r")" = off ]
check $? "Not now: off"
r=$(hub PUT "/v1/cameras/$cam/cloud-video" '{"on":true}')
[ "$(jq -r .cloudVideo <<< "$r")" = on ]
check $? "turned on"
for stream in sub main; do
  last=$(soak "$stream" "${SOAK_SECS:-20}")
  say "$stream, the last second: $(jq -c '{second, frames, size, state, audio: (.audio | {packets, samples, concealed})}' <<< "$last")"
  [ "$(jq '.frames > 50 and .state == "connected" and .audio.packets > 300' <<< "$last")" = true ]
  check $? "live view on $stream plays through Arlo's stream (RTSPS, the fake's authority and domain checked), with sound"
done
say "the fake's media server: $(fake GET /_fake/state | jq -c '{streamsStarted, streamsNotMobile, plays, framesSent, audioFramesSent, mediaRefused}')"

say ""
say "### 5. Arlo's stream stops when nobody watches"
ended=0
start=$(ms)
for _ in $(seq 1 240); do
  st=$(fake GET /_fake/state)
  [ "$(jq .playing <<< "$st")" = 0 ] && [ "$(jq '.streamsStopped >= 1' <<< "$st")" = true ] && { ended=1; break; }
  sleep 0.5
done
say "the fake cloud, $(( $(ms) - start )) ms after the last soak: $(jq -c '{streamsStarted, streamsStopped, playing}' <<< "$st")"
[ "$ended" = 1 ]
check $? "no Arlo stream left once the soaks ended (activityState idle sent)"

say ""
say "### 6. motion, a person, a doorbell press"
st=$(fake GET /_fake/state)
say "base station subscriptions so far: $(jq -c '{basePings, cameraPings}' <<< "$st")"
[ "$(jq '(.basePings.FAKEBS0001 // 0) >= 1 and .cameraPings == 0' <<< "$st")" = true ]
check $? "the base station told to publish (every minute); no camera pinged"
before=$(ms)
fake POST "/_fake/motion/$CAMERA?on=1&person=1"
for _ in $(seq 1 40); do
  ev=$(events_kinds "$cam")
  [ "$(jq 'index("motion") != null and index("person") != null' <<< "$ev")" = true ] && break
  sleep 0.5
done
say "events: $ev, within $(( $(ms) - before )) ms"
[ "$(jq 'index("motion") != null and index("person") != null' <<< "$ev")" = true ]
check $? "the motion and Arlo's person as events"
fake POST "/_fake/motion/$CAMERA?on=0"
d=$(jq -cn --arg e "$EMAIL" --arg p "$PASS" '{brand:"arlo",host:"",username:$e,password:$p,channel:2,name:"Front Door"}' | add)
door=$(jq -r .id <<< "$d")
cam=$door wait_online
before=$(ms)
fake POST "/_fake/ding/$DOORBELL"
for _ in $(seq 1 40); do
  ev=$(events_kinds "$door")
  [ "$(jq 'index("visitor") != null' <<< "$ev")" = true ] && break
  sleep 0.5
done
say "the doorbell's events: $ev, within $(( $(ms) - before )) ms"
[ "$(jq 'index("visitor") != null' <<< "$ev")" = true ] && [ "$(fake GET /_fake/state | jq .cameraPings)" = 0 ]
check $? "the doorbell (on Wi-Fi alone, never pinged) pressed: a visitor event"
cam=$yard

say ""
say "### 7. the session: renewed, signed out, signed in again"
h1=$(stored_login_hash)
fake POST /_fake/expire
curl -ksS -o /dev/null "$API/v1/cameras/$cam/snapshot?stream=main" -H "Authorization: Bearer $owner"
# The snapshot is a presigned link (no token): the hub notices at its next
# call to Arlo, the base station's subscription within the minute.
start=$(ms)
for _ in $(seq 1 180); do [ "$(stored_login_hash)" != "$h1" ] && break; sleep 0.5; done
st=$(fake GET /_fake/state)
[ "$(stored_login_hash)" != "$h1" ] && [ "$(jq .codesSent <<< "$st")" = 1 ] && [ "$(jq '.trustedSignIns >= 1' <<< "$st")" = true ]; renewed=$?
say "the new login stored $(( $(ms) - start )) ms after Arlo dropped the session: $(jq -c '{codesSent, trustedSignIns, trustCookies}' <<< "$st")"
check "$renewed" "Arlo dropped the session: signed in again with the trusted browser (no code), the newest login stored"
fake POST /_fake/revoke
for _ in $(seq 1 80); do [ "$(hub GET "/v1/cameras/$cam" | jq -r .status)" = auth_failed ] && break; sleep 0.5; done
[ "$(hub GET "/v1/cameras/$cam" | jq -r .status)" = auth_failed ] && [ "$(fake GET /_fake/state | jq .codesSent)" = 1 ]
check $? "signed out in Arlo's app: auth_failed (the app says Sign in to Arlo again), no code sent by the hub itself"
r=$(jq -cn --arg p "$PASS" '{password:$p}' | curl -ksS -X PUT "$API/v1/cameras/$cam/password" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-)
[ "$(jq -r .error.code <<< "$r")" = maker_code_needed ]
check $? "signing in again: Arlo's code asked for"
r=$(jq -cn --arg p "$PASS" --arg c "$CODE" '{password:$p,makerCode:$c}' | curl -ksS -X PUT "$API/v1/cameras/$cam/password" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-)
wait_online
check $? "signed in again: online"

say ""
# The fake's tokens, cookies and links all start with these.
for secret in "$PASS" "$CODE" fake-arlo-tok fake-arlo-pre fake-trust fake-egress fake-fac fake-bac; do
  n=$(grep -c -F -- "$secret" "$PRIV/hub.log")
  [ "$n" = 0 ] || say "found in the hub's log: a ${#secret}-character secret, $n times"
done
[ "$(grep -c -F -e "$PASS" -e "$CODE" -e fake-arlo-tok -e fake-arlo-pre -e fake-trust -e fake-egress -e fake-fac -e fake-bac "$PRIV/hub.log")" = 0 ]
check $? "no password, code, token, cookie or stream link in the hub's log"
sqlite3 "$PRIV/hub/hub.db" .dump > "$PRIV/hub.dump"
[ "$(grep -c -F -e "$PASS" -e "$CODE" -e fake-arlo-tok -e fake-trust -e fake-egress "$PRIV/hub.dump")" = 0 ]
check $? "nor in the clear in the hub's database (only inside the camera's kept login)"
hub DELETE "/v1/cameras/$door" > /dev/null
hub DELETE "/v1/cameras/$cam" > /dev/null

say ""
say "failures: $fails"
exit "$fails"
