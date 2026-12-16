#!/usr/bin/env bash
# Wyze through its cloud (ADR 0070), against the fake Wyze cloud
# (`camstead-wyze`'s `fake_wyze`: the sign-in with the developer key and
# Wyze's code by text, the refresh, the device list with a Cam v3, a Video
# Doorbell v2, a Battery Cam Pro, a Cam Pan v4 and a plug, the event list,
# thumbnails, the web viewer's get-streams with its signature checked, a
# Kinesis channel whose str0m master sends a test pattern and an Opus tone
# and answers sendrecv). No real Wyze account, key or camera. A fresh hub
# built with `qa` (--no-cloud) pointed at the fake with
# CAMSTEAD_QA_WYZE_CLOUD, then:
#   1. sign in through POST /v1/cameras: no key refused before anything is
#      sent, Wyze's text (maker_code_needed, ***89), a wrong code, the code:
#      the account's cameras listed;
#   2. the porch camera, the doorbell and the battery camera added, the
#      Pan v4 refused (no Kinesis); only the refresh token kept; a picture
#      from Wyze's thumbnail;
#   3. live view refused before the owner's yes (the API's 409 and a
#      headless Chrome soak that gets no frame; nothing asked of Wyze);
#   4. "Not now", then on: 20 s soaks with sound over Kinesis on the porch
#      camera and the doorbell (whose signed address comes encoded twice);
#      the battery camera never asked for;
#   5. every live view ended soon after the soaks;
#   6. motion with a person and the doorbell's press, from the event list;
#   7. the access token refused: refreshed, the newest refresh token
#      stored; revoked: auth_failed; signed in again with the password, the
#      key and Wyze's code;
#   8. nothing secret in the hub's log, nor in the clear in its database.
# From the repo root:
#   nix develop .#rust -c docs/qa/2026-10-23-wyze-furbo/wyze_qa.sh <out>
set -uo pipefail
OUT=${1:?the output folder}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
PRIV=$ROOT/docs/qa/2026-10-23-wyze-furbo/private/wyze
PORT=19510 UDP=19511 DEV=19512 WZ=19500
mkdir -p "$OUT" "$PRIV"
rm -rf "$PRIV/hub"
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
fails=0
check() { if [ "$1" = 0 ]; then say "ok: $2"; else say "FAILED: $2"; fails=$((fails + 1)); fi; }
# The fake account's made-up login and developer key (camstead_wyze::fake).
EMAIL=owner@example.com PASS=Fake-wyze-pass-1 CODE=135790
KEYID=fake-key-id-0001 APIKEY=not-a-real-wyze-api-key-0000000001
CAM=FAKE0000CAM1 DOOR=FAKE0000DB02 BAT=FAKE0000BAT3
FAKE=http://127.0.0.1:$WZ
fake() { curl -sS -X "$1" "$FAKE$2"; }
add() { # json body
  curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-
}
put_password() { # json body
  curl -ksS -X PUT "$API/v1/cameras/$cam/password" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-
}
signin() { # code channel → the preset's add body, with the key
  jq -cn --arg e "$EMAIL" --arg p "$PASS" --arg c "$1" --argjson ch "$2" --arg k "$KEYID" --arg a "$APIKEY" \
    '{preset:"wyze-cloud",host:"",username:$e,password:$p,channel:$ch,makerCode:(if $c == "" then null else $c end),makerKey:{keyId:$k,apiKey:$a}}'
}
soak() { # stream seconds: headless Chrome on the hub's console; prints the last second's report
  local stream=$1 secs=$2 chrome tmp
  tmp=$(mktemp -d /dev/shm/cs-wz-XXXXXX)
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
until_event() { # camera kind seconds → the kinds seen
  local ev=
  for _ in $(seq 1 $(($3 * 2))); do
    ev=$(events_kinds "$1")
    [ "$(jq --arg k "$2" 'index($k) != null' <<< "$ev")" = true ] && break
    sleep 0.5
  done
  printf '%s' "$ev"
}

(cd "$ROOT/hub" && cargo build -q -p camstead-wyze --features fake --example fake_wyze) || exit 1
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --features qa) || exit 1
"$ROOT/hub/target/debug/examples/fake_wyze" --port "$WZ" > "$PRIV/fake.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 40); do curl -s -o /dev/null "$FAKE/_fake/state" && break; sleep 0.25; done
export CAMSTEAD_QA_WYZE_CLOUD=$FAKE/
start_qa_hub
say "the hub: $(cd "$ROOT" && git log -1 --format='%h'); the fake Wyze cloud on $FAKE (Wyze's code by text)"

say ""
say "### 1. sign in with the developer key and Wyze's code"
r=$(jq -cn --arg e "$EMAIL" --arg p "$PASS" '{preset:"wyze-cloud",host:"",username:$e,password:$p}' | add)
[ "$(jq -r .error.code <<< "$r")" = invalid_request ] && [ "$(fake GET /_fake/state | jq '.logins + .keyRefused')" = 0 ]
check $? "no developer key: refused by the hub ($(jq -r .error.code <<< "$r")), nothing sent to Wyze"
r=$(signin "" null | add)
say "the account and the key: $(jq -c '{code: .error.code, sentTo: .error.details.sentTo}' <<< "$r")"
[ "$(jq -r .error.code <<< "$r")" = maker_code_needed ] && [ "$(jq -r .error.details.sentTo <<< "$r")" = '***89' ] &&
  [ "$(fake GET /_fake/state | jq .codesSent)" = 1 ]
check $? "Wyze texted its code (maker_code_needed, ***89)"
r=$(signin 000000 null | add)
[ "$(jq -r .error.code <<< "$r")" = maker_code_wrong ]
check $? "another code: maker_code_wrong"
r=$(signin "$CODE" null | add)
say "with the code: $(jq -c '.error | {code, device: {kind: .device.kind, channels: [.device.channels[] | {channel, name, model}]}}' <<< "$r")"
[ "$(jq -r .error.device.kind <<< "$r")" = account ] && [ "$(jq '.error.device.channels | length' <<< "$r")" = 4 ] &&
  [ "$(jq -r '.error.device.channels[2].model' <<< "$r")" = "Cam v3" ]
check $? "the account's cameras and doorbells to choose: four, the plug left out"

say ""
say "### 2. three cameras added, the Pan v4 refused"
added() { # channel name → id (the brand, 0-based, no code or key: the sign-in is kept)
  jq -cn --arg e "$EMAIL" --arg p "$PASS" --argjson ch "$1" --arg n "$2" '{brand:"wyze",host:"",username:$e,password:$p,channel:$ch,name:$n}' |
    add | jq -r .id
}
porch=$(added 2 "Front Porch") door=$(added 1 "Front Door") yard=$(added 0 "Back Yard")
for id in "$porch" "$door" "$yard"; do
  say "  $(hub GET "/v1/cameras/$id" | jq -c '{name, model, host, cloudVideo, capabilities: {cloudVideo: .capabilities.cloudVideo, detections: .capabilities.detections, battery: .capabilities.battery}}')"
done
r=$(jq -cn --arg e "$EMAIL" --arg p "$PASS" '{brand:"wyze",host:"",username:$e,password:$p,channel:3}' | add)
say "the Pan v4: $(jq -c '.error | {code, message}' <<< "$r")"
[ "$(jq -r .error.code <<< "$r")" = unsupported ]
check $? "the Cam Pan v4 (Agora only) refused"
[ "$(hub GET "/v1/cameras/$porch" | jq -r .cloudVideo)" = ask ] && [ "$(fake GET /_fake/state | jq .signIns)" = 1 ]
check $? "video through Wyze: not asked yet; one sign-in for the whole add"
n=$(sqlite3 "$PRIV/hub/hub.db" "select count(*) from cameras where password like 'wyze1.%'")
[ "$n" = 3 ]
check $? "each camera keeps Wyze's refresh token (wyze1.…), not the password or the key"
cam=$porch wait_online
code=$(curl -ksS -o "$PRIV/snapshot.jpg" -w '%{http_code}' "$API/v1/cameras/$porch/snapshot" -H "Authorization: Bearer $owner")
[ "$code" = 200 ] && [ "$(fake GET /_fake/state | jq '.streams | length')" = 0 ]
check $? "the porch camera's picture: Wyze's thumbnail (HTTP $code), no live view asked for"

say ""
say "### 3. no video before the owner says"
cam=$porch
r=$(hub POST "/v1/cameras/$cam/live" '{"stream":"sub","sdp":"v=0"}')
[ "$(jq -r .error.code <<< "$r")" = cloud_video_off ]
check $? "live view: 409 cloud_video_off"
last=$(soak sub 8)
say "a soak on the console meanwhile, the last second: $(jq -c '{second, frames, state}' <<< "${last:-{\}}")"
[ "$(jq '(.frames // 0) == 0' <<< "${last:-{\}}")" = true ]
check $? "the console's viewer got no frame"
[ "$(fake GET /_fake/state | jq '(.streams | length) == 0 and .kvsViewers == 0')" = true ]
check $? "nothing asked of Wyze's stream service"

say ""
say "### 4. Not now, then on: a soak on each"
r=$(hub PUT "/v1/cameras/$porch/cloud-video" '{"on":false}')
[ "$(jq -r .cloudVideo <<< "$r")" = off ]
check $? "Not now: off"
for pair in "$porch:Cam v3" "$door:Video Doorbell v2 (its address encoded twice)"; do
  cam=${pair%%:*} kind=${pair#*:}
  hub PUT "/v1/cameras/$cam/cloud-video" '{"on":true}' > /dev/null
  last=$(soak sub "${SOAK_SECS:-20}")
  say "$kind, the last second: $(jq -c '{second, frames, size, state, audio: (.audio | {packets, samples, concealed})}' <<< "${last:-{\}}")"
  [ "$(jq '.frames > 50 and .state == "connected" and .audio.packets > 300' <<< "${last:-{\}}")" = true ]
  check $? "live view over Kinesis plays, with sound: $kind"
done
st=$(fake GET /_fake/state)
say "the fake: $(jq -c '{streams, badSignatures, kvsViewers, kvsRefused}' <<< "$st")"
[ "$(jq --arg b "$BAT" '.streams[$b] == null and .badSignatures == 0 and .kvsRefused == 0' <<< "$st")" = true ]
check $? "every get-streams signed right, no address refused, the battery camera never asked for"

say ""
say "### 5. the views end when nobody watches"
ended=0
start=$(ms)
for _ in $(seq 1 240); do
  st=$(fake GET /_fake/state)
  [ "$(jq '.kvsNow == 0' <<< "$st")" = true ] && { ended=1; break; }
  sleep 0.5
done
say "the fake, $(( $(ms) - start )) ms after the last soak: $(jq -c '{kvsViewers, kvsNow, kvsEnded}' <<< "$st")"
[ "$ended" = 1 ]
check $? "no view left once the soaks ended"

say ""
say "### 6. motion with a person, and a doorbell press"
cam=$door wait_online
sleep 2
before=$(ms)
fake POST "/_fake/motion/$CAM?person=1"
ev=$(until_event "$porch" person 30)
say "the porch camera's events: $ev, within $(( $(ms) - before )) ms"
[ "$(jq 'index("motion") != null and index("person") != null' <<< "$ev")" = true ]
check $? "motion with a person (event 1, tag 101) as motion and person events"
before=$(ms)
fake POST "/_fake/ding/$DOOR"
ev=$(until_event "$door" visitor 30)
say "the doorbell's events: $ev, within $(( $(ms) - before )) ms"
[ "$(jq 'index("visitor") != null' <<< "$ev")" = true ]
check $? "the doorbell's press (event 10) as a visitor event"

say ""
say "### 7. the token: refreshed, revoked, signed in again"
cam=$porch
h1=$(stored_login_hash)
fake POST /_fake/expire
curl -ksS -o /dev/null "$API/v1/cameras/$cam/snapshot?stream=main" -H "Authorization: Bearer $owner"
for _ in $(seq 1 120); do [ "$(stored_login_hash)" != "$h1" ] && break; sleep 0.5; done
[ "$(stored_login_hash)" != "$h1" ] && [ "$(fake GET /_fake/state | jq '.refreshes >= 1')" = true ]
check $? "Wyze refused the access token (2001): refreshed, the newest refresh token stored"
fake POST /_fake/revoke
until_status "$cam" auth_failed 240
check $? "revoked: auth_failed (the app says Sign in to Wyze again)"
r=$(jq -cn --arg p "$PASS" --arg k "$KEYID" --arg a "$APIKEY" '{password:$p,makerKey:{keyId:$k,apiKey:$a}}' | put_password)
[ "$(jq -r .error.code <<< "$r")" = maker_code_needed ]
check $? "signing in again: the password and the key, then Wyze's text"
r=$(jq -cn --arg p "$PASS" --arg k "$KEYID" --arg a "$APIKEY" --arg c "$CODE" '{password:$p,makerCode:$c,makerKey:{keyId:$k,apiKey:$a}}' | put_password)
until_status "$cam" online 60
check $? "signed in again with the code: online"
[ "$(hub GET "/v1/cameras/$cam" | jq -r .cloudVideo)" = on ]
check $? "the owner's answer stays"

say ""
secrets=("$PASS" "$APIKEY" "$CODE" fakesmssession fakecodesession faketok fakerfr fakekvssig fakethumbsig fakepicsig X-Amz-Signature X-Amz-Credential access_token)
for secret in "${secrets[@]}"; do
  n=$(grep -c -F -- "$secret" "$PRIV/hub.log")
  [ "$n" = 0 ] || say "found in the hub's log: a ${#secret}-character secret, $n times"
done
args=()
for secret in "${secrets[@]}"; do args+=(-e "$secret"); done
[ "$(grep -c -F "${args[@]}" "$PRIV/hub.log")" = 0 ]
check $? "no password, API key, code, session, token, Kinesis signature or presigned link in the hub's log"
sqlite3 "$PRIV/hub/hub.db" .dump > "$PRIV/hub.dump"
[ "$(grep -c -F -e "$PASS" -e "$APIKEY" -e faketok -e fakerfr -e fakekvssig -e fakethumbsig "$PRIV/hub.dump")" = 0 ]
check $? "nor in the clear in the hub's database (only inside the cameras' kept login)"
for id in "$porch" "$door" "$yard"; do hub DELETE "/v1/cameras/$id" > /dev/null; done

say ""
say "failures: $fails"
exit "$fails"
