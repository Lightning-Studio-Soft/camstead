#!/usr/bin/env bash
# Blink through its cloud (ADR 0066), against the fake Blink cloud
# (`camstead-blink`'s `fake_blink`: the OAuth sign-in with its PIN, a
# network with a Sync Module and two cameras, a Mini and a doorbell, clips,
# thumbnails, live-view commands and an immis server with a test pattern
# and a tone behind the fake's own authority; its views last 15 s here,
# Blink's 5 minutes shortened). No real Blink account, no real device, no
# siren. A fresh hub built with `qa` (--no-cloud) pointed at the fake with
# CAMSTEAD_QA_BLINK_CLOUD, its authority and domain, then:
#   1. sign in through POST /v1/cameras: Blink's PIN asked for, a wrong
#      PIN refused, the account's cameras listed (the Sync Module's two, a
#      Mini, a doorbell);
#   2. the Sync Module's first camera added; only Blink's refresh token
#      kept, never the password;
#   3. live view refused before the owner's yes (the API's 409 and a
#      headless Chrome soak that gets no frame; no live view asked of
#      Blink);
#   4. "Not now", then on: 20 s soaks of sub and main with sound, each
#      across one of Blink's view ends (the hub starts the next view);
#   5. the view ended and marked done soon after the soak;
#   6. motion and the doorbell's press, from the polled clips, as events;
#   7. the token turned over (the newest stored), revoked (auth_failed),
#      and signed in again with a new PIN;
#   8. nothing secret in the hub's log, nor in the clear in its database.
# From the repo root:
#   nix develop .#rust -c docs/qa/2026-10-22-arlo-blink/blink_qa.sh <out>
set -uo pipefail
OUT=${1:?the output folder}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
PRIV=$ROOT/docs/qa/2026-10-22-arlo-blink/private/blink
PORT=19244 UDP=19254 DEV=19284 BLINK=19220 IMMIS=19221
VIEW_SECS=${VIEW_SECS:-15}
mkdir -p "$OUT" "$PRIV"
rm -rf "$PRIV/hub"
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
fails=0
check() { if [ "$1" = 0 ]; then say "ok: $2"; else say "FAILED: $2"; fails=$((fails + 1)); fi; }
# The fake account's made-up login (camstead_blink::fake::Options).
EMAIL=owner@example.com PASS=Fake-blink-pass-1 PIN=135790 CAMERA=101 DOORBELL=301
FAKE=http://127.0.0.1:$BLINK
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

(cd "$ROOT/hub" && cargo build -q -p camstead-blink --features fake --example fake_blink) || exit 1
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --features qa) || exit 1
"$ROOT/hub/target/debug/examples/fake_blink" --port "$BLINK" --immis-port "$IMMIS" --duration "$VIEW_SECS" \
  --ca-out "$PRIV/fake-ca.pem" > "$PRIV/fake.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 40); do curl -s -o /dev/null "$FAKE/_fake/state" && break; sleep 0.25; done
export CAMSTEAD_QA_BLINK_CLOUD=$FAKE/ CAMSTEAD_QA_BLINK_CA=$PRIV/fake-ca.pem CAMSTEAD_QA_BLINK_DOMAIN=blink.test
start_qa_hub
say "the hub: $(cd "$ROOT" && git log -1 --format='%h'); the fake Blink cloud on $FAKE, live view on $IMMIS (views of $VIEW_SECS s)"

say ""
say "### 1. sign in"
r=$(jq -cn --arg e "$EMAIL" --arg p "$PASS" '{preset:"blink",host:"",username:$e,password:$p}' | add)
say "email and password: $(jq -c .error <<< "$r" | sed "s/$PASS//g")"
[ "$(jq -r .error.code <<< "$r")" = maker_code_needed ] && [ "$(jq -r .error.details.sentTo <<< "$r")" = "your phone" ]
check $? "Blink asked for its PIN (sent to your phone)"
r=$(jq -cn --arg e "$EMAIL" --arg p "$PASS" '{preset:"blink",host:"",username:$e,password:$p,makerCode:"000000"}' | add)
[ "$(jq -r .error.code <<< "$r")" = maker_code_wrong ]
check $? "a wrong PIN: maker_code_wrong"
r=$(jq -cn --arg e "$EMAIL" --arg p "$PASS" --arg c "$PIN" '{preset:"blink",host:"",username:$e,password:$p,makerCode:$c}' | add)
say "with the PIN: $(jq -c '.error | {code, device: {kind: .device.kind, name: .device.name, channels: [.device.channels[] | {channel, name, model, online}]}}' <<< "$r")"
[ "$(jq -r .error.device.kind <<< "$r")" = account ] && [ "$(jq '.error.device.channels | length' <<< "$r")" = 4 ] &&
  [ "$(jq -r '.error.device.channels[0].model' <<< "$r")" = "Outdoor 4, Home" ]
check $? "the account's cameras to choose: the Sync Module's two, a Mini, a doorbell"

say ""
say "### 2. the Sync Module's camera"
start=$(ms)
c=$(jq -cn --arg e "$EMAIL" --arg p "$PASS" '{brand:"blink",host:"",username:$e,password:$p,channel:0,name:"Back Yard"}' | add)
cam=$(jq -r .id <<< "$c")
[ -n "$cam" ] && [ "$cam" != null ] || fail "the camera wasn't added: $c"
yard=$cam
say "added in $(( $(ms) - start )) ms: $(jq -c '{brand, model, host, status, cloudVideo, capabilities: {cloudVideo: .capabilities.cloudVideo, detections: .capabilities.detections, battery: .capabilities.battery, audio: .capabilities.audio}}' <<< "$c")"
[ "$(jq -r .cloudVideo <<< "$c")" = ask ]
check $? "video through Blink: not asked yet (ask)"
stored=$(sqlite3 "$PRIV/hub/hub.db" "select count(*) from cameras where id = '$cam' and password = '$PASS'")
[ "$stored" = 0 ] && [ "$(fake GET /_fake/state | jq .pinsSent)" = 1 ] && [ "$(fake GET /_fake/state | jq .badHardwareIds)" = 0 ]
check $? "the password isn't kept (Blink's refresh token is), one PIN for the whole add, a UUID hardware id"
wait_online
code=$(curl -ksS -o "$PRIV/snapshot.jpg" -w '%{http_code}' "$API/v1/cameras/$cam/snapshot" -H "Authorization: Bearer $owner")
[ "$code" = 200 ] && [ "$(fake GET /_fake/state | jq .newThumbnails)" = 0 ]
check $? "a snapshot: Blink's last thumbnail (HTTP $code), no camera woken for a new one"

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
say "the fake cloud: $(jq -c '{liveViews, immisLogins}' <<< "$st")"
[ "$(jq '.liveViews == 0 and .immisLogins == 0' <<< "$st")" = true ]
check $? "no live view asked of Blink"

say ""
say "### 4. Not now, then on"
r=$(hub PUT "/v1/cameras/$cam/cloud-video" '{"on":false}')
[ "$(jq -r .cloudVideo <<< "$r")" = off ]
check $? "Not now: off"
r=$(hub PUT "/v1/cameras/$cam/cloud-video" '{"on":true}')
[ "$(jq -r .cloudVideo <<< "$r")" = on ]
check $? "turned on"
for stream in sub main; do
  before=$(fake GET /_fake/state | jq .immisEndedByServer)
  last=$(soak "$stream" "${SOAK_SECS:-20}")
  st=$(fake GET /_fake/state)
  say "$stream, the last second: $(jq -c '{second, frames, size, state, audio: (.audio | {packets, samples, concealed})}' <<< "$last")"
  say "  the fake's live view: $(jq -c '{liveViews, immisLogins, immisEndedByServer, keepalives, latencyReports, pongs, commandReads, framesSent, audioFramesSent}' <<< "$st")"
  [ "$(jq '.frames > 50 and .state == "connected" and .audio.packets > 300' <<< "$last")" = true ]
  check $? "live view on $stream plays through Blink's immis (TLS checked against the fake's authority and domain), with sound"
  [ "$(jq .immisEndedByServer <<< "$st")" -gt "$before" ]
  check $? "Blink ended a view during the soak and the hub started the next"
done
st=$(fake GET /_fake/state)
[ "$(jq '.keepalives >= 2 and .latencyReports >= 20 and .pongs >= 2 and .commandReads >= 2 and .immisRefused == 0' <<< "$st")" = true ]
check $? "the hub kept the views alive: keepalives, latency reports, pongs, the command read"

say ""
say "### 5. the view ends when nobody watches"
ended=0
start=$(ms)
for _ in $(seq 1 240); do
  st=$(fake GET /_fake/state)
  [ "$(jq .immisNow <<< "$st")" = 0 ] && { ended=1; break; }
  sleep 0.5
done
sleep 2
st=$(fake GET /_fake/state)
say "the fake cloud, $(( $(ms) - start )) ms after the last soak: $(jq -c '{liveViews, immisNow, immisEndedByClient, immisEndedByServer, commandsDone}' <<< "$st")"
[ "$ended" = 1 ] && [ "$(jq '.commandsDone >= 1' <<< "$st")" = true ]
check $? "no view left once the soaks ended, and its command marked done"

say ""
say "### 6. motion and a doorbell press"
before=$(ms)
fake POST "/_fake/motion/$CAMERA"
for _ in $(seq 1 120); do
  ev=$(events_kinds "$cam")
  [ "$(jq 'index("motion") != null' <<< "$ev")" = true ] && break
  sleep 0.5
done
say "events: $ev, within $(( $(ms) - before )) ms (Blink's clips are polled every 30 s)"
[ "$(jq 'index("motion") != null' <<< "$ev")" = true ]
check $? "the clip as a motion event"
d=$(jq -cn --arg e "$EMAIL" --arg p "$PASS" '{brand:"blink",host:"",username:$e,password:$p,channel:3,name:"Front Door"}' | add)
door=$(jq -r .id <<< "$d")
cam=$door wait_online
sleep 2
before=$(ms)
fake POST "/_fake/ding/$DOORBELL"
for _ in $(seq 1 120); do
  ev=$(events_kinds "$door")
  [ "$(jq 'index("visitor") != null' <<< "$ev")" = true ] && break
  sleep 0.5
done
say "the doorbell's events: $ev, within $(( $(ms) - before )) ms"
[ "$(jq 'index("visitor") != null' <<< "$ev")" = true ]
check $? "the doorbell's press as a visitor event"
cam=$yard

say ""
say "### 7. the token: turned over, revoked, signed in again"
h1=$(stored_login_hash)
fake POST /_fake/expire
curl -ksS -o /dev/null "$API/v1/cameras/$cam/snapshot?stream=main" -H "Authorization: Bearer $owner"
for _ in $(seq 1 40); do [ "$(stored_login_hash)" != "$h1" ] && break; sleep 0.5; done
[ "$(stored_login_hash)" != "$h1" ]
check $? "Blink turned the token over; the hub stored the newest"
fake POST /_fake/revoke
for _ in $(seq 1 120); do [ "$(hub GET "/v1/cameras/$cam" | jq -r .status)" = auth_failed ] && break; sleep 0.5; done
[ "$(hub GET "/v1/cameras/$cam" | jq -r .status)" = auth_failed ]
check $? "revoked: auth_failed (the app says Sign in to Blink again)"
r=$(jq -cn --arg p "$PASS" '{password:$p}' | curl -ksS -X PUT "$API/v1/cameras/$cam/password" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-)
[ "$(jq -r .error.code <<< "$r")" = maker_code_needed ]
check $? "signing in again: Blink's PIN asked for"
r=$(jq -cn --arg p "$PASS" --arg c "$PIN" '{password:$p,makerCode:$c}' | curl -ksS -X PUT "$API/v1/cameras/$cam/password" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-)
wait_online
check $? "signed in again: online"

say ""
for secret in "$PASS" "$PIN" fake-blink-rt fake-blink-at fake-blink-code fake-csrf fake-oauth-session FAKECONN; do
  n=$(grep -c -F -- "$secret" "$PRIV/hub.log")
  [ "$n" = 0 ] || say "found in the hub's log: a ${#secret}-character secret, $n times"
done
[ "$(grep -c -F -e "$PASS" -e "$PIN" -e fake-blink-rt -e fake-blink-at -e fake-blink-code -e fake-csrf -e fake-oauth-session -e FAKECONN "$PRIV/hub.log")" = 0 ]
check $? "no password, PIN, token, code, cookie or live-view link in the hub's log"
sqlite3 "$PRIV/hub/hub.db" .dump > "$PRIV/hub.dump"
[ "$(grep -c -F -e "$PASS" -e "$PIN" -e fake-blink-rt -e fake-blink-at -e FAKECONN "$PRIV/hub.dump")" = 0 ]
check $? "nor in the clear in the hub's database (only inside the camera's kept login)"
hub DELETE "/v1/cameras/$door" > /dev/null
hub DELETE "/v1/cameras/$cam" > /dev/null

say ""
say "failures: $fails"
exit "$fails"
