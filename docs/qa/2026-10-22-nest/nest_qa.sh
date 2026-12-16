#!/usr/bin/env bash
# Google Nest through Google's SDM API (ADR 0064), against the fake Google
# (`camstead-nest`'s `fake_nest`: OAuth, the consent page, the SDM API with
# a WebRTC doorbell and an RTSP camera, a Pub/Sub subscription, a str0m
# test-pattern sender and an RTSPS server behind the fake's own authority).
# No real Google account, project, token or device. A fresh hub built with
# `qa` (--no-cloud) pointed at the fake with CAMSTEAD_QA_NEST_CLOUD (and the
# fake's authority with CAMSTEAD_QA_NEST_CA), then:
#   1. sign in through POST /v1/cameras: Google's consent page asked for
#      (maker_consent_needed), followed as a browser does, another
#      consent's address refused, the shared devices listed (kind account);
#   2. the doorbell (WebRTC) and the camera (RTSP) added; only the refresh
#      token with the client kept, never the secret as typed;
#   3. live view refused before the owner's yes (the API's 409 and a
#      headless Chrome soak on the hub's console that gets no frame; the
#      fake handed out no stream);
#   4. "Not now", then on: 20 s soaks of the doorbell's sub and main and
#      the camera's sub, with sound;
#   5. Google's streams stopped soon after the soaks;
#   6. a motion, a person and a chime as hub events, the camera's with
#      Google's event picture;
#   7. the access token refreshed (the refresh token kept as it is), access
#      revoked (auth_failed), and allowed again through the consent page;
#   8. nothing secret in the hub's log or its database.
# From the repo root:
#   nix develop .#rust -c docs/qa/2026-10-22-nest/nest_qa.sh <out>
set -uo pipefail
OUT=${1:?the output folder}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
PRIV=$ROOT/docs/qa/2026-10-22-nest/private/run
PORT=19143 UDP=19153 DEV=19183 NEST=19190 RTSPS=19191
mkdir -p "$OUT" "$PRIV"
rm -rf "$PRIV/hub"
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
fails=0
check() { if [ "$1" = 0 ]; then say "ok: $2"; else say "FAILED: $2"; fails=$((fails + 1)); fi; }
# The fake's made-up project and client (camstead_nest::fake::Options).
PROJECT=0f1e2d3c-fake-4000-8000-00000000c0de
CLIENT=100000000001-fakeclient0000000000000000000.apps.googleusercontent.com
SECRET=GOCSPX-fake-nest-secret-00000
SUB=projects/fake-cloud-1/subscriptions/camstead-nest
DOORBELL=fake-doorbell-1 CAMERA=fake-camera-2
FAKE=http://127.0.0.1:$NEST
fake() { curl -sS -X "$1" "$FAKE$2"; }
state() { fake GET /_fake/state; }

add() { # json body
  curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-
}
form() { # [code] [channel]: the add form's request
  jq -cn --arg p "$PROJECT" --arg s "$SECRET" --arg c "$CLIENT" --arg sub "$SUB" --arg code "${1:-}" --arg ch "${2:-}" \
    '{brand:"nest",host:"",username:$p,password:$s,oauth:{clientId:$c,subscription:$sub,code:(if $code == "" then null else $code end)}}
     + (if $ch == "" then {} else {channel:($ch|tonumber)} end)'
}
browser() { # url: where a browser ends up (the consent page redirects)
  curl -sS -o /dev/null -w '%{redirect_url}' "$1"
}
soak() { # camera stream seconds: headless Chrome on the hub's console; prints the last second's report
  local cam=$1 stream=$2 secs=$3 chrome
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
online() { # camera id
  for _ in $(seq 1 80); do [ "$(hub GET "/v1/cameras/$1" | jq -r .status)" = online ] && return 0; sleep 0.5; done
  return 1
}
stored_hash() { sqlite3 "$PRIV/hub/hub.db" "select password from cameras where id = '$1'" | sha256sum | cut -c1-12; }

(cd "$ROOT/hub" && cargo build -q -p camstead-nest --features fake --example fake_nest) || exit 1
# A QA build of the hub: it takes Google's address and the fake's authority
# from the environment (never a release build).
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --features qa) || exit 1
"$ROOT/hub/target/debug/examples/fake_nest" --port "$NEST" --rtsps-port "$RTSPS" --ca "$PRIV/ca.der" > "$PRIV/fake.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 40); do curl -s -o /dev/null "$FAKE/_fake/state" && break; sleep 0.25; done
export CAMSTEAD_QA_NEST_CLOUD=$FAKE/ CAMSTEAD_QA_NEST_CA=$PRIV/ca.der
start_qa_hub
say "the hub: $(cd "$ROOT" && git log -1 --format='%h'); the fake Google on $FAKE, RTSPS on $RTSPS"

say ""
say "### 1. sign in"
r=$(form | add)
say "the form: $(jq -c '.error | {code, url: (.details.url | sub("client_id=[^&]*"; "client_id=…"))}' <<< "$r")"
url=$(jq -r .error.details.url <<< "$r")
[ "$(jq -r .error.code <<< "$r")" = maker_consent_needed ] && [[ "$url" == "$FAKE/partnerconnections/$PROJECT/auth?"* ]]
check $? "Google's consent page asked for (maker_consent_needed), for the owner's project"
back=$(browser "$url")
say "the browser ends on: $(sed -E 's/code=[^&]*/code=…/' <<< "$back")"
[[ "$back" == "https://www.google.com/?state="*"&code="* ]]
check $? "the consent sends the browser to https://www.google.com with a state and a code"
forged=$(sed -E 's/state=[^&]*/state=0000/' <<< "$back")
r=$(form "$forged" | add)
[ "$(jq -r .error.code <<< "$r")" = maker_code_wrong ] && [ "$(state | jq .exchanges)" = 0 ]
check $? "another consent's address: maker_code_wrong, and the code wasn't spent"
r=$(form "$back" | add)
say "with the code: $(jq -c '.error | {code, device: {kind: .device.kind, name: .device.name, channels: [.device.channels[] | {channel, name, model}]}}' <<< "$r")"
[ "$(jq -r .error.device.kind <<< "$r")" = account ] && [ "$(jq '.error.device.channels | length' <<< "$r")" = 2 ]
check $? "the shared camera and doorbell, to choose"

say ""
say "### 2. the doorbell and the camera"
start=$(ms)
c=$(form "" 1 | add)
door=$(jq -r .id <<< "$c")
[ -n "$door" ] && [ "$door" != null ] || fail "the doorbell wasn't added: $c"
say "the doorbell in $(( $(ms) - start )) ms: $(jq -c '{name, brand, model, host, status, cloudVideo, capabilities: {cloudVideo: .capabilities.cloudVideo, detections: .capabilities.detections, talk: .capabilities.talk, audio: .capabilities.audio}}' <<< "$c")"
c=$(form "" 0 | add)
cam=$(jq -r .id <<< "$c")
[ -n "$cam" ] && [ "$cam" != null ] || fail "the camera wasn't added: $c"
say "the camera: $(jq -c '{name, model, cloudVideo, capabilities: {detections: .capabilities.detections}}' <<< "$c")"
[ "$(hub GET "/v1/cameras/$door" | jq -r .cloudVideo)" = ask ] && [ "$(jq -r .cloudVideo <<< "$c")" = ask ]
check $? "video through Google: not asked yet (ask) for either"
[ "$(hub GET "/v1/cameras/$door" | jq -r .capabilities.talk)" = false ]
check $? "no talk: Google's API has no talk-back"
kept=$(sqlite3 "$PRIV/hub/hub.db" "select count(*) from cameras where brand = 'nest' and password like 'nest1.%'")
plain=$(sqlite3 "$PRIV/hub/hub.db" "select count(*) from cameras where password = '$SECRET'")
st=$(state)
[ "$kept" = 2 ] && [ "$plain" = 0 ] && [ "$(jq '.consents == 1 and .exchanges == 1' <<< "$st")" = true ]
check $? "kept: the refresh token with the client (nest1.), never the secret as typed; one consent for both"
online "$door" && online "$cam"
check $? "both online (the Pub/Sub pull answered)"

say ""
say "### 3. no video before the owner says"
r=$(hub POST "/v1/cameras/$door/live" '{"stream":"sub","sdp":"v=0"}')
[ "$(jq -r .error.code <<< "$r")" = cloud_video_off ]
check $? "live view: 409 cloud_video_off"
last=$(soak "$door" sub 8)
say "a soak on the console meanwhile, the last second: $(jq -c '{second, frames, state}' <<< "$last")"
[ "$(jq '(.frames // 0) == 0' <<< "$last")" = true ]
check $? "the console's viewer got no frame"
st=$(state)
say "the fake Google: $(jq -c '{streams, commands}' <<< "$st")"
[ "$(jq '.streams == 0 and (.commands | length) == 0' <<< "$st")" = true ]
check $? "no stream asked of Google"

say ""
say "### 4. Not now, then on"
r=$(hub PUT "/v1/cameras/$door/cloud-video" '{"on":false}')
[ "$(jq -r .cloudVideo <<< "$r")" = off ]
check $? "Not now: off"
for id in "$door" "$cam"; do hub PUT "/v1/cameras/$id/cloud-video" '{"on":true}' > /dev/null; done
[ "$(hub GET "/v1/cameras/$door" | jq -r .cloudVideo)" = on ] && [ "$(hub GET "/v1/cameras/$cam" | jq -r .cloudVideo)" = on ]
check $? "turned on for both"
for pair in "$door sub WebRTC" "$door main WebRTC" "$cam sub RTSPS"; do
  read -r id stream how <<< "$pair"
  last=$(soak "$id" "$stream" "${SOAK_SECS:-20}")
  say "$how $stream, the last second: $(jq -c '{second, frames, size, state, audio: (.audio | {packets, samples, concealed})}' <<< "$last")"
  [ "$(jq '.frames > 50 and .state == "connected" and .audio.packets > 500' <<< "$last")" = true ]
  check $? "live view on $stream plays through Google's $how, with sound"
done
st=$(state)
say "the fake Google: $(jq -c '{streams, extended, expired, rtspsPlays, rtspsRefused, refusedOffers, framesSent}' <<< "$st")"
[ "$(jq '.rtspsPlays >= 1 and .rtspsRefused == 0 and .refusedOffers == 0' <<< "$st")" = true ]
check $? "Google's RTSPS server played (its certificate checked through the fake's authority), and its WebRTC took the offers"

say ""
say "### 5. Google's streams stop when nobody watches"
ended=0
start=$(ms)
for _ in $(seq 1 240); do
  st=$(state)
  [ "$(jq .streamsNow <<< "$st")" = 0 ] && { ended=1; break; }
  sleep 0.5
done
say "the fake Google, $(( $(ms) - start )) ms after the last soak: $(jq -c '{streams, streamsNow, stopped, expired}' <<< "$st")"
[ "$ended" = 1 ] && [ "$(jq '.stopped >= 2 and .expired == 0' <<< "$st")" = true ]
check $? "no stream left once the soaks ended: the hub stopped them (StopWebRtcStream, StopRtspStream)"

say ""
say "### 6. a motion, a person and a chime"
before=$(ms)
fake POST "/_fake/motion/$CAMERA"
sleep 1
fake POST "/_fake/motion/$DOORBELL?person=1"
fake POST "/_fake/chime/$DOORBELL"
for _ in $(seq 1 40); do
  ev_cam=$(hub GET "/v1/events?cameraId=$cam" | jq -c '[.events[] | .kind] | unique')
  ev_door=$(hub GET "/v1/events?cameraId=$door" | jq -c '[.events[] | .kind] | unique')
  [ "$(jq 'index("motion") != null' <<< "$ev_cam")" = true ] &&
    [ "$(jq 'index("person") != null and index("visitor") != null' <<< "$ev_door")" = true ] && break
  sleep 0.5
done
say "events: the camera $ev_cam, the doorbell $ev_door, within $(( $(ms) - before )) ms"
[ "$(jq 'index("motion") != null' <<< "$ev_cam")" = true ] && [ "$(jq 'index("person") != null and index("visitor") != null' <<< "$ev_door")" = true ]
check $? "motion on the camera, a person and a chime (visitor) on the doorbell"
for _ in $(seq 1 20); do
  pic=$(hub GET "/v1/events?cameraId=$cam" | jq '[.events[] | select(.kind == "motion" and .hasSnapshot)] | length')
  [ "$pic" -ge 1 ] && break
  sleep 0.5
done
say "the camera's events with a picture: $pic; the fake: $(state | jq -c '{images, imagesRefused, acks, queued}')"
[ "$pic" -ge 1 ] && [ "$(state | jq '.images >= 1 and .queued == 0')" = true ]
check $? "the camera's motion has Google's event picture, and every Pub/Sub message was acknowledged"

say ""
say "### 7. the token: refreshed, revoked, allowed again"
h1=$(stored_hash "$door")
r1=$(state | jq .refreshes)
fake POST /_fake/expire
fake POST "/_fake/motion/$CAMERA"
for _ in $(seq 1 40); do [ "$(state | jq .refreshes)" -gt "$r1" ] && break; sleep 0.5; done
[ "$(state | jq .refreshes)" -gt "$r1" ] && [ "$(stored_hash "$door")" = "$h1" ]
check $? "the access token refreshed; the refresh token stays (Google's don't turn over)"
fake POST /_fake/revoke
for _ in $(seq 1 80); do [ "$(hub GET "/v1/cameras/$door" | jq -r .status)" = auth_failed ] && break; sleep 0.5; done
[ "$(hub GET "/v1/cameras/$door" | jq -r .status)" = auth_failed ]
check $? "revoked: auth_failed (the app says Sign in to Google again)"
pw() { curl -ksS -X PUT "$API/v1/cameras/$door/password" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-; }
r=$(jq -cn '{password:"",oauth:{}}' | pw)
[ "$(jq -r .error.code <<< "$r")" = maker_consent_needed ]
check $? "signing in again: Google's consent page asked for"
back=$(browser "$(jq -r .error.details.url <<< "$r")")
r=$(jq -cn --arg c "$back" '{password:"",oauth:{code:$c}}' | pw)
online "$door"
check $? "allowed again: online"
[ "$(stored_hash "$door")" != "$h1" ] && [ "$(hub GET "/v1/cameras/$door" | jq -r .cloudVideo)" = on ]
check $? "the new refresh token kept; the owner's answer (on) stays"

say ""
say "### 8. nothing secret in the log or the database"
leaks=0
for secret in "$SECRET" 4/0Afake 1//0fake ya29.fake g.0.fake fake-extension- fake-media-session- "auth=g"; do
  n=$(grep -c -F -- "$secret" "$PRIV/hub.log")
  [ "$n" = 0 ] || { say "found in the hub's log: a ${#secret}-character secret, $n times"; leaks=1; }
done
[ "$leaks" = 0 ]
check $? "no client secret, code, token, stream link or session in the hub's log"
sqlite3 "$PRIV/hub/hub.db" .dump > "$PRIV/dump.sql"
leaks=0
for secret in "$SECRET" 4/0Afake 1//0fake ya29.fake g.0.fake; do
  n=$(grep -c -F -- "$secret" "$PRIV/dump.sql")
  [ "$n" = 0 ] || { say "found in the database: a ${#secret}-character secret, $n times"; leaks=1; }
done
inline=$(grep -c -F 'nest1.' "$PRIV/dump.sql")
cams=$(sqlite3 "$PRIV/hub/hub.db" "select count(*) from cameras where password like 'nest1.%'")
say "the kept login (nest1.) appears in $inline lines of the dump, $cams of them the cameras' passwords"
[ "$leaks" = 0 ] && [ "$inline" = "$cams" ]
check $? "no secret in the clear in the database; the kept login only as each camera's password (sealed with the phone's key in Phone only)"
for id in "$door" "$cam"; do hub DELETE "/v1/cameras/$id" > /dev/null; done

say ""
say "failures: $fails"
exit "$fails"
