#!/usr/bin/env bash
# SimpliSafe through its cloud (ADR 0068), against the fake SimpliSafe cloud
# (`camstead-simplisafe`'s `fake_simplisafe`: Auth0's sign-in page and token
# endpoint, two systems' cameras, the media server's FLV, the app hub's live
# views, a LiveKit server and a Kinesis channel reached only through the
# fake's TURN relay, the event socket; LiveKit's ten-minute sessions
# shortened to 10 s). No real SimpliSafe account, no real device, no alarm:
# the fake has nothing to arm or disarm. A fresh hub built with `qa`
# (--no-cloud) pointed at the fake with CAMSTEAD_QA_SIMPLISAFE_CLOUD, then:
#   1. sign in through POST /v1/cameras: SimpliSafe's page named
#      (maker_consent_needed), the page signed in on as a browser would,
#      a wrong address refused, the account's cameras listed;
#   2. a SimpliCam (FLV), the Outdoor Camera (LiveKit) and the Wireless
#      Indoor Camera (Kinesis) added; only the refresh token kept;
#   3. live view refused before the owner's yes (the API's 409 and a
#      headless Chrome soak that gets no frame; nothing asked of SimpliSafe);
#   4. "Not now", then on: 20 s soaks with sound on each path (LiveKit's
#      across one of its session ends);
#   5. every live view ended soon after the soaks;
#   6. motion and the doorbell's press, from the event socket, as events;
#   7. the privacy shutter closed for the alarm's mode: privacy, no picture
#      or video asked; open again: online;
#   8. the token turned over (the newest stored), revoked (auth_failed),
#      and signed in again on SimpliSafe's page;
#   9. nothing secret in the hub's log, nor in the clear in its database.
# From the repo root:
#   nix develop .#rust -c docs/qa/2026-10-22-simplisafe-canary/simplisafe_qa.sh <out>
set -uo pipefail
OUT=${1:?the output folder}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
PRIV=$ROOT/docs/qa/2026-10-22-simplisafe-canary/private/simplisafe
PORT=19410 UDP=19411 DEV=19412 SS=19400 TURN=19401
SESSION_SECS=${SESSION_SECS:-10}
mkdir -p "$OUT" "$PRIV"
rm -rf "$PRIV/hub"
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
fails=0
check() { if [ "$1" = 0 ]; then say "ok: $2"; else say "FAILED: $2"; fails=$((fails + 1)); fi; }
# The fake account's made-up login (camstead_simplisafe::fake).
EMAIL=owner@example.com PASS=Fake-simplisafe-pass-1
LIVING=fa1ce000000000000000000000000001 DOOR=fa1ce000000000000000000000000002
YARD=fa1ce000000000000000000000000003 HALL=fa1ce000000000000000000000000004
FAKE=http://127.0.0.1:$SS
fake() { curl -sS -X "$1" "$FAKE$2"; }
add() { # json body
  curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-
}
put_password() { # json body
  curl -ksS -X PUT "$API/v1/cameras/$cam/password" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-
}
# The owner's browser on SimpliSafe's page: the page, its form, then the
# address the page ends on (the app's com.simplisafe.mobile://… redirect).
browser() { # url → the address
  local page session
  page=$(curl -sS "$1")
  session=$(printf '%s' "$page" | sed -n 's/.*name="session" value="\([^"]*\)".*/\1/p')
  curl -sS -o /dev/null -w '%{redirect_url}' -X POST "$FAKE/u/login" \
    --data-urlencode "session=$session" --data-urlencode "username=$EMAIL" --data-urlencode "password=$PASS"
}
soak() { # stream seconds: headless Chrome on the hub's console; prints the last second's report
  local stream=$1 secs=$2 chrome tmp
  tmp=$(mktemp -d /dev/shm/cs-ss-XXXXXX)
  TMPDIR=$tmp google-chrome-stable --headless=new --disable-gpu --no-first-run --user-data-dir="$tmp/chrome" \
    --autoplay-policy=no-user-gesture-required \
    "http://127.0.0.1:$DEV/?soak=$stream&seconds=$secs&audio=1&camera=$cam" > "$PRIV/chrome-$stream.log" 2>&1 &
  chrome=$!
  pids+=($chrome)
  sleep $((secs + 10))
  kill "$chrome" 2> /dev/null
  rm -rf "$tmp"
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
status_of() { hub GET "/v1/cameras/$1" | jq -r .status; }
until_status() { # camera status seconds
  for _ in $(seq 1 $(($3 * 2))); do [ "$(status_of "$1")" = "$2" ] && return 0; sleep 0.5; done
  return 1
}

(cd "$ROOT/hub" && cargo build -q -p camstead-simplisafe --features fake --example fake_simplisafe) || exit 1
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --features qa) || exit 1
"$ROOT/hub/target/debug/examples/fake_simplisafe" --port "$SS" --turn-port "$TURN" --livekit-seconds "$SESSION_SECS" --rotate \
  > "$PRIV/fake.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 40); do curl -s -o /dev/null "$FAKE/_fake/state" && break; sleep 0.25; done
export CAMSTEAD_QA_SIMPLISAFE_CLOUD=$FAKE/
start_qa_hub
say "the hub: $(cd "$ROOT" && git log -1 --format='%h'); the fake SimpliSafe cloud on $FAKE, its TURN relay on UDP $TURN (LiveKit sessions of $SESSION_SECS s, only through the relay)"

say ""
say "### 1. sign in"
r=$(jq -cn --arg e "$EMAIL" '{preset:"simplisafe",host:"",username:$e,password:""}' | add)
url=$(jq -r .error.details.url <<< "$r")
say "the email: $(jq -c '{code: .error.code, page: (.error.details.url | split("?")[0])}' <<< "$r")"
[ "$(jq -r .error.code <<< "$r")" = maker_consent_needed ] && [ "$(fake GET /_fake/state | jq .pages)" = 0 ]
check $? "SimpliSafe's page named (maker_consent_needed); the hub opened nothing itself"
back=$(browser "$url")
say "the page ended on: $(printf '%s' "$back" | sed 's/code=[^&]*/code=…/')"
case $back in com.simplisafe.mobile://*code=*) true ;; *) false ;; esac
check $? "signed in on the page as a browser: the app's address, with its code"
r=$(jq -cn --arg e "$EMAIL" '{preset:"simplisafe",host:"",username:$e,password:"",oauth:{code:"not-the-code"}}' | add)
[ "$(jq -r .error.code <<< "$r")" = maker_code_wrong ]
check $? "another code: maker_code_wrong"
r=$(jq -cn --arg e "$EMAIL" --arg c "$back" '{preset:"simplisafe",host:"",username:$e,password:"",oauth:{code:$c}}' | add)
say "with the address: $(jq -c '.error | {code, device: {kind: .device.kind, channels: [.device.channels[] | {channel, name, model}]}}' <<< "$r")"
[ "$(jq -r .error.device.kind <<< "$r")" = account ] && [ "$(jq '.error.device.channels | length' <<< "$r")" = 5 ] &&
  [ "$(jq -r '.error.device.channels[0].model' <<< "$r")" = "SimpliCam, Home" ]
check $? "the account's cameras to choose: two systems', five"

say ""
say "### 2. three cameras, one per live view"
added() { # channel name → id
  jq -cn --arg e "$EMAIL" --argjson ch "$1" --arg n "$2" '{brand:"simplisafe",host:"",username:$e,password:"",channel:$ch,name:$n}' | add | jq -r .id
}
living=$(added 0 "Living Room") yard=$(added 2 "Back Yard") hall=$(added 3 "Hallway")
for id in "$living" "$yard" "$hall"; do
  say "  $(hub GET "/v1/cameras/$id" | jq -c '{name, model, host, cloudVideo, capabilities: {cloudVideo: .capabilities.cloudVideo, detections: .capabilities.detections, battery: .capabilities.battery}}')"
done
[ "$(hub GET "/v1/cameras/$living" | jq -r .cloudVideo)" = ask ] && [ "$(fake GET /_fake/state | jq .signIns)" = 1 ]
check $? "video through SimpliSafe: not asked yet; one sign-in for the whole add"
n=$(sqlite3 "$PRIV/hub/hub.db" "select count(*) from cameras where password like 'ss1.%'")
[ "$n" = 3 ]
check $? "each camera keeps SimpliSafe's refresh token (ss1.…), no password typed anywhere"
cam=$living wait_online
code=$(curl -ksS -o "$PRIV/snapshot.jpg" -w '%{http_code}' "$API/v1/cameras/$living/snapshot" -H "Authorization: Bearer $owner")
[ "$code" = 200 ]
check $? "the SimpliCam's picture from the media server (HTTP $code)"

say ""
say "### 3. no video before the owner says"
cam=$living
r=$(hub POST "/v1/cameras/$cam/live" '{"stream":"sub","sdp":"v=0"}')
[ "$(jq -r .error.code <<< "$r")" = cloud_video_off ]
check $? "live view: 409 cloud_video_off"
last=$(soak sub 8)
say "a soak on the console meanwhile, the last second: $(jq -c '{second, frames, state}' <<< "${last:-{\}}")"
[ "$(jq '(.frames // 0) == 0' <<< "${last:-{\}}")" = true ]
check $? "the console's viewer got no frame"
st=$(fake GET /_fake/state)
[ "$(jq '.flvViews == 0 and .liveViewCalls == 0 and .livekitJoins == 0 and .kvsViewers == 0' <<< "$st")" = true ]
check $? "nothing asked of SimpliSafe's media servers"

say ""
say "### 4. Not now, then on: a soak on each live view"
r=$(hub PUT "/v1/cameras/$living/cloud-video" '{"on":false}')
[ "$(jq -r .cloudVideo <<< "$r")" = off ]
check $? "Not now: off"
for pair in "$living:FLV" "$yard:LiveKit" "$hall:Kinesis"; do
  cam=${pair%%:*} kind=${pair##*:}
  hub PUT "/v1/cameras/$cam/cloud-video" '{"on":true}' > /dev/null
  before=$(fake GET /_fake/state | jq .livekitEndedByServer)
  last=$(soak sub "${SOAK_SECS:-20}")
  st=$(fake GET /_fake/state)
  say "$kind, the last second: $(jq -c '{second, frames, size, state, audio: (.audio | {packets, samples, concealed})}' <<< "${last:-{\}}")"
  [ "$(jq '.frames > 50 and .state == "connected" and .audio.packets > 300' <<< "${last:-{\}}")" = true ]
  check $? "live view over $kind plays, with sound"
  if [ "$kind" = LiveKit ]; then
    say "  the fake: $(jq -c '{liveViewCalls, livekitJoins, livekitEndedByServer, wakes, wokenUnwatched, turn}' <<< "$st")"
    [ "$(jq .livekitEndedByServer <<< "$st")" -gt "$before" ] && [ "$(jq '.turn.relayedIn > 100' <<< "$st")" = true ]
    check $? "LiveKit through the TURN relay; a session ended and the hub opened the next"
  fi
done
st=$(fake GET /_fake/state)
[ "$(jq '.wokenUnwatched == 0 and .shutterOpened == 0 and .alarmRequests == 0' <<< "$st")" = true ]
check $? "no camera woken that nobody watched; no shutter opened; nothing asked of the alarm"

say ""
say "### 5. the views end when nobody watches"
ended=0
start=$(ms)
for _ in $(seq 1 240); do
  st=$(fake GET /_fake/state)
  [ "$(jq '.flvNow == 0 and .livekitNow == 0 and .kvsNow == 0' <<< "$st")" = true ] && { ended=1; break; }
  sleep 0.5
done
say "the fake, $(( $(ms) - start )) ms after the last soak: $(jq -c '{flvViews, flvNow, livekitJoins, livekitNow, livekitLeftByClient, kvsViewers, kvsNow, kvsEnded}' <<< "$st")"
[ "$ended" = 1 ]
check $? "no view left once the soaks ended"

say ""
say "### 6. motion and a doorbell press"
before=$(ms)
fake POST "/_fake/motion/$LIVING"
for _ in $(seq 1 60); do
  ev=$(events_kinds "$living")
  [ "$(jq 'index("motion") != null' <<< "$ev")" = true ] && break
  sleep 0.5
done
say "the SimpliCam's events: $ev, within $(( $(ms) - before )) ms"
[ "$(jq 'index("motion") != null' <<< "$ev")" = true ]
check $? "camera motion (1170) as a motion event"
door=$(added 1 "Front Door")
cam=$door wait_online
sleep 1
before=$(ms)
fake POST "/_fake/ding/$DOOR"
for _ in $(seq 1 60); do
  ev=$(events_kinds "$door")
  [ "$(jq 'index("visitor") != null' <<< "$ev")" = true ] && break
  sleep 0.5
done
say "the doorbell's events: $ev, within $(( $(ms) - before )) ms"
[ "$(jq 'index("visitor") != null' <<< "$ev")" = true ]
check $? "the doorbell's press (1458) as a visitor event"

say ""
say "### 7. the privacy shutter"
opened=$(fake GET /_fake/state | jq .shutterOpened)
fake POST "/_fake/shutter/$LIVING/1"
until_status "$living" privacy 90
check $? "closed for the alarm's mode: the SimpliCam is in privacy mode"
code=$(curl -ksS -o /dev/null -w '%{http_code}' "$API/v1/cameras/$living/snapshot?stream=main" -H "Authorization: Bearer $owner")
[ "$(fake GET /_fake/state | jq .shutterOpened)" = "$opened" ]
check $? "no picture or video asked meanwhile (the snapshot answered $code)"
fake POST "/_fake/shutter/$LIVING/0"
until_status "$living" online 90
check $? "open again: online"

say ""
say "### 8. the token: turned over, revoked, signed in again"
cam=$living
h1=$(stored_login_hash)
fake POST /_fake/expire
fake POST "/_fake/motion/$LIVING"
sleep 2
curl -ksS -o /dev/null "$API/v1/cameras/$cam/snapshot?stream=main" -H "Authorization: Bearer $owner"
for _ in $(seq 1 60); do [ "$(stored_login_hash)" != "$h1" ] && break; sleep 0.5; done
[ "$(stored_login_hash)" != "$h1" ]
check $? "SimpliSafe turned the refresh token over; the hub stored the newest"
fake POST /_fake/revoke
until_status "$cam" auth_failed 120
check $? "revoked: auth_failed (the app says Sign in to SimpliSafe again)"
r=$(printf '%s' '{"password":"","oauth":{}}' | put_password)
[ "$(jq -r .error.code <<< "$r")" = maker_consent_needed ]
check $? "signing in again: SimpliSafe's page again"
back=$(browser "$(jq -r .error.details.url <<< "$r")")
r=$(jq -cn --arg c "$back" '{password:"",oauth:{code:$c}}' | put_password)
until_status "$cam" online 60
check $? "signed in again: online"

say ""
code=$(printf '%s' "$back" | sed -n 's/.*code=\([^&]*\).*/\1/p')
secrets=("$PASS" "$code" fake-ss-rt fake-ss-at fake-ss-live fake-ss-code fake-turn- fake-login-session X-Amz-Signature access_token)
for secret in "${secrets[@]}"; do
  n=$(grep -c -F -- "$secret" "$PRIV/hub.log")
  [ "$n" = 0 ] || say "found in the hub's log: a ${#secret}-character secret, $n times"
done
args=()
for secret in "${secrets[@]}"; do args+=(-e "$secret"); done
[ "$(grep -c -F "${args[@]}" "$PRIV/hub.log")" = 0 ]
check $? "no password, code, token, live-view token, TURN password or signature in the hub's log"
sqlite3 "$PRIV/hub/hub.db" .dump > "$PRIV/hub.dump"
[ "$(grep -c -F -e "$PASS" -e "$code" -e fake-ss-rt -e fake-ss-at -e fake-ss-live -e fake-turn- "$PRIV/hub.dump")" = 0 ]
check $? "nor in the clear in the hub's database (only inside the cameras' kept login)"
for id in "$living" "$yard" "$hall" "$door"; do hub DELETE "/v1/cameras/$id" > /dev/null; done

say ""
say "failures: $fails"
exit "$fails"
