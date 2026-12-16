#!/usr/bin/env bash
# Tuya and Smart Life cameras through Tuya's cloud (ADR 0067), against the
# fake Tuya cloud (`camstead-tuya`'s `fake_tuya`: the signed token and
# business APIs, every signature checked; a linked account with a wired
# camera, a battery doorbell and a plug; the message service as Pulsar's
# WebSocket consumer with AES-GCM messages; an RTSPS media server with a
# test pattern and a G.711 tone behind the fake's own authority, a Digest
# login per allocated link). No real Tuya or Smart Life account, no real
# device, no siren. A fresh hub built with `qa` (--no-cloud) pointed at the
# fake with CAMSTEAD_QA_TUYA_CLOUD, its authority (CAMSTEAD_QA_TUYA_CA) and
# domain, then:
#   1. the project and the account link through POST /v1/cameras: a wrong
#      secret refused, no account linked yet (not_in_account), then the
#      linked account's cameras listed (the plug left out);
#   2. both cameras added; the secret is kept only inside the cameras'
#      (sealed) login, never in the clear; one data-center search for both;
#   3. live view refused before the owner's yes (the API's 409 and a
#      headless Chrome soak on the hub's console that gets no frame; no
#      allocation asked of the fake);
#   4. "Not now", then on: 20 s soaks of sub and main with sound;
#   5. Tuya's view closed soon after the soak;
#   6. motion with a person, and the doorbell pressed, as hub events
#      (the battery doorbell never woken by an allocation);
#   7. the token renewed with its refresh token, the secret reset on
#      Tuya's platform (auth_failed), the old one refused, the new one given
#      (both cameras online again);
#   8. nothing secret in the hub's log, nor in the clear in its database.
# From the repo root:
#   nix develop .#rust -c docs/qa/2026-10-22-tuya/tuya_qa.sh <out>
set -uo pipefail
OUT=${1:?the output folder}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
PRIV=$ROOT/docs/qa/2026-10-22-tuya/private/run
PORT=19343 UDP=19353 DEV=19383 TUYA=19310 MEDIA=19311
mkdir -p "$OUT" "$PRIV"
rm -rf "$PRIV/hub"
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
fails=0
check() { if [ "$1" = 0 ]; then say "ok: $2"; else say "FAILED: $2"; fails=$((fails + 1)); fi; }
# The fake project's made-up keys (camstead_tuya::fake::Options).
ID=fakeaccessid00000001 SECRET=not-a-real-tuya-secret-000000001 NEW_SECRET=not-a-real-tuya-secret-000000002
CAMERA=fakevdevo0000000cam1 DOORBELL=fakevdevo0000000door
FAKE=http://127.0.0.1:$TUYA
fake() { curl -sS -X "$1" "$FAKE$2"; }

add() { # json body
  curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-
}
put_secret() { # secret
  jq -cn --arg p "$1" '{password:$p}' |
    curl -ksS -X PUT "$API/v1/cameras/$cam/password" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-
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
    jq -c --arg s "$stream" --arg c "$cam" 'select(.soak == $s and .camera == $c)' | tail -1 > "$PRIV/soak.json"
  if [ -s "$PRIV/soak.json" ]; then cat "$PRIV/soak.json"; else echo '{}'; fi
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
events_kinds() { hub GET "/v1/events?cameraId=$1" | jq -c '[.events[] | .kind] | unique'; }
status_of() { hub GET "/v1/cameras/$1" | jq -r .status; }

(cd "$ROOT/hub" && cargo build -q -p camstead-tuya --features fake --example fake_tuya) || exit 1
# A QA build of the hub: it takes Tuya's address from the environment
# (never a release build).
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --features qa) || exit 1
"$ROOT/hub/target/debug/examples/fake_tuya" --port "$TUYA" --media-port "$MEDIA" --ca-out "$PRIV/fake-ca.pem" > "$PRIV/fake.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 40); do curl -s -o /dev/null "$FAKE/_fake/state" && break; sleep 0.25; done
export CAMSTEAD_QA_TUYA_CLOUD=$FAKE/ CAMSTEAD_QA_TUYA_CA=$PRIV/fake-ca.pem CAMSTEAD_QA_TUYA_DOMAIN=tuya.test
start_qa_hub
say "the hub: $(cd "$ROOT" && git log -1 --format='%h') (and the working tree); the fake Tuya cloud on $FAKE, its media server on $MEDIA"

say ""
say "### 1. the project and the account link"
r=$(jq -cn --arg i "$ID" '{preset:"tuya-cloud",host:"",username:$i,password:"wrong-secret-of-the-project-00000"}' | add)
say "a wrong secret: $(jq -c .error <<< "$r")"
[ "$(jq -r .error.code <<< "$r")" = camera_auth_failed ] && [ "$(fake GET /_fake/state | jq '.badSignatures >= 1 and .grants == 0')" = true ]
check $? "a wrong Access Secret: Tuya refuses the signature (camera_auth_failed)"
fake POST /_fake/unlink/1
r=$(jq -cn --arg i "$ID" --arg p "$SECRET" '{preset:"tuya-cloud",host:"",username:$i,password:$p}' | add)
say "no app account linked yet: $(jq -c .error <<< "$r")"
[ "$(jq -r .error.code <<< "$r")" = not_in_account ]
check $? "no Smart Life account linked to the project: not_in_account (the app says to link it)"
fake POST /_fake/unlink/0
r=$(jq -cn --arg i "$ID" --arg p "$SECRET" '{preset:"tuya-cloud",host:"",username:$i,password:$p}' | add)
say "linked: $(jq -c '.error | {code, device: {kind: .device.kind, name: .device.name, channels: [.device.channels[] | {channel, name, model, online, battery: .capabilities.battery, detections: .capabilities.detections}]}}' <<< "$r")"
[ "$(jq -r .error.device.kind <<< "$r")" = account ] && [ "$(jq '.error.device.channels | length' <<< "$r")" = 2 ] &&
  [ "$(jq -r '.error.device.channels[1].model' <<< "$r")" = "Video Doorbell" ]
check $? "the linked account's cameras to choose: the camera and the doorbell (the plug left out)"
say "the fake cloud: $(fake GET /_fake/state | jq -c '{grants, devicePages, deviceLists, badSignatures}')"

say ""
say "### 2. both cameras added"
grants=$(fake GET /_fake/state | jq .grants)
start=$(ms)
c=$(jq -cn --arg i "$ID" --arg p "$SECRET" '{preset:"tuya-cloud",host:"",username:$i,password:$p,channel:1}' | add)
cam=$(jq -r .id <<< "$c")
[ -n "$cam" ] && [ "$cam" != null ] || fail "the camera wasn't added: $c"
garage=$cam
say "added in $(( $(ms) - start )) ms: $(jq -c '{name, brand, model, host, status, cloudVideo, capabilities: {cloudVideo: .capabilities.cloudVideo, detections: .capabilities.detections, battery: .capabilities.battery, audio: .capabilities.audio, snapshot: .capabilities.snapshot}}' <<< "$c")"
[ "$(jq -r .cloudVideo <<< "$c")" = ask ] && [ "$(jq -r .capabilities.cloudVideo <<< "$c")" = tuya ]
check $? "video through Tuya: not asked yet (ask)"
d=$(jq -cn --arg i "$ID" --arg p "$SECRET" '{preset:"tuya-cloud",host:"",username:$i,password:$p,channel:2}' | add)
door=$(jq -r .id <<< "$d")
say "the doorbell: $(jq -c '{name, model, capabilities: {detections: .capabilities.detections, battery: .capabilities.battery}}' <<< "$d")"
[ -n "$door" ] && [ "$door" != null ] && [ "$(jq -r .capabilities.battery <<< "$d")" = true ]
check $? "the battery doorbell added from the same sign-in"
stored=$(sqlite3 "$PRIV/hub/hub.db" "select count(*) from cameras where password like '%$SECRET%'")
st=$(fake GET /_fake/state)
say "Tuya tokens granted while adding both: $(( $(jq .grants <<< "$st") - grants ))"
[ "$stored" = 0 ] && [ "$(jq .grants <<< "$st")" = "$grants" ]
check $? "the secret is kept only inside the cameras' login (tuya1., sealed in Phone only); the listing's sign-in served both"
wait_online
cam=$door wait_online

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
say "the fake cloud: $(jq -c '{allocations, plays}' <<< "$st")"
[ "$(jq '(.allocations | length) == 0 and .plays == 0' <<< "$st")" = true ]
check $? "no view allocated by Tuya"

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
  check $? "live view on $stream plays through Tuya's view (RTSPS: the fake's authority and domain checked, the link's Digest login), with sound"
done
say "the fake's media server: $(fake GET /_fake/state | jq -c '{allocations, plays, framesSent, audioFramesSent, mediaRefused, digestRefused, linksLapsed}')"

say ""
say "### 5. Tuya's view closes when nobody watches"
ended=0
start=$(ms)
for _ in $(seq 1 240); do
  st=$(fake GET /_fake/state)
  [ "$(jq .playing <<< "$st")" = 0 ] && { ended=1; break; }
  sleep 0.5
done
say "the fake cloud, $(( $(ms) - start )) ms after the last soak: $(jq -c '{plays, playing, teardowns}' <<< "$st")"
[ "$ended" = 1 ]
check $? "no Tuya view left once the soaks ended"

say ""
say "### 6. motion, a person, a doorbell press"
st=$(fake GET /_fake/state)
say "the message service: $(jq -c '{mqNow, mqConnections, mqRefused}' <<< "$st")"
[ "$(jq '.mqNow == 1' <<< "$st")" = true ]
check $? "one consumer of Tuya's message service for the project"
before=$(ms)
fake POST "/_fake/motion/$CAMERA?person=1"
for _ in $(seq 1 40); do
  ev=$(events_kinds "$garage")
  [ "$(jq 'index("motion") != null and index("person") != null' <<< "$ev")" = true ] && break
  sleep 0.5
done
say "the camera's events: $ev, within $(( $(ms) - before )) ms"
[ "$(jq 'index("motion") != null and index("person") != null' <<< "$ev")" = true ]
check $? "the motion and Tuya's person (alarm_message ipc_human) as events"
before=$(ms)
fake POST "/_fake/ding/$DOORBELL"
for _ in $(seq 1 40); do
  ev=$(events_kinds "$door")
  [ "$(jq 'index("visitor") != null' <<< "$ev")" = true ] && break
  sleep 0.5
done
st=$(fake GET /_fake/state)
say "the doorbell's events: $ev, within $(( $(ms) - before )) ms; acknowledged $(jq .acked <<< "$st") of $(jq .published <<< "$st")"
[ "$(jq 'index("visitor") != null' <<< "$ev")" = true ] && [ "$(jq '.allocations | has("fakevdevo0000000door") | not' <<< "$st")" = true ]
check $? "the doorbell pressed: a visitor event (and it was never woken for a view)"

say ""
say "### 7. the token renewed, the secret reset, given again"
fake POST /_fake/expire
before=$(fake GET /_fake/state | jq .refreshes)
last=$(soak sub 8)
st=$(fake GET /_fake/state)
say "a view after Tuya's token lapsed: $(jq -c '{second, frames, state}' <<< "$last"); $(jq -c '{grants, refreshes, staleTokens}' <<< "$st")"
[ "$(jq --argjson b "$before" '.refreshes > $b' <<< "$st")" = true ] && [ "$(jq '(.frames // 0) > 20' <<< "$last")" = true ]
check $? "Tuya's token lapsed: renewed with its refresh token, the view plays"
fake POST /_fake/revoke
start=$(ms)
for _ in $(seq 1 120); do [ "$(status_of "$cam")" = auth_failed ] && break; sleep 0.5; done
say "auth_failed $(( $(ms) - start )) ms after the secret was reset: $(status_of "$garage") and $(status_of "$door")"
[ "$(status_of "$cam")" = auth_failed ]
check $? "the secret reset on Tuya's platform: auth_failed (the app says Sign in to Tuya again)"
r=$(put_secret "$SECRET")
[ "$(jq -r .error.code <<< "$r")" = camera_auth_failed ]
check $? "the old secret again: refused, nothing kept"
r=$(put_secret "$NEW_SECRET")
say "the new secret: $(jq -c '{status, cloudVideo}' <<< "$r")"
wait_online
for _ in $(seq 1 120); do [ "$(status_of "$door")" = online ] && break; sleep 0.5; done
[ "$(status_of "$door")" = online ] && [ "$(sqlite3 "$PRIV/hub/hub.db" "select count(distinct password) from cameras")" = 1 ]
check $? "the new secret: both cameras online again, the same new login stored for both"

say ""
# The fake's tokens, links, link passwords and signatures all start with these.
for secret in "$SECRET" "$NEW_SECRET" faketok fakerfr fakepw fakesig fakelink; do
  n=$(grep -c -F -- "$secret" "$PRIV/hub.log")
  [ "$n" = 0 ] || say "found in the hub's log: a ${#secret}-character secret, $n times"
done
[ "$(grep -c -F -e "$SECRET" -e "$NEW_SECRET" -e faketok -e fakerfr -e fakepw -e fakesig -e fakelink "$PRIV/hub.log")" = 0 ]
check $? "no secret, token, stream link or link login in the hub's log"
sqlite3 "$PRIV/hub/hub.db" .dump > "$PRIV/hub.dump"
[ "$(grep -c -F -e "$SECRET" -e "$NEW_SECRET" -e faketok -e fakerfr -e fakepw -e fakelink "$PRIV/hub.dump")" = 0 ]
check $? "nor in the clear in the hub's database (only inside the cameras' kept login)"
hub DELETE "/v1/cameras/$door" > /dev/null
hub DELETE "/v1/cameras/$garage" > /dev/null

say ""
say "failures: $fails"
exit "$fails"
