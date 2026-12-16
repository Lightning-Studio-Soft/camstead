#!/usr/bin/env bash
# Vivint cameras (ADR 0072), against the fake Vivint cloud
# (`camstead-vivint`'s `fake_vivint`: id.vivint.com's sign-in with PKCE and
# a texted code, the API's reads, PubNub's subscribe, and two RTSP servers
# on loopback, the panel's proxy and the front door camera's own stream,
# with a test pattern and an Opus tone behind logins it can turn over; no
# alarm). No real Vivint account, panel or camera; nothing is armed,
# disarmed or sounded. A fresh hub built with `qa` (--no-cloud) pointed at
# the fake with CAMSTEAD_QA_VIVINT_CLOUD, then:
#   1. without the opt-in: maker_cloud_off, nothing sent to Vivint;
#   2. the sign-in: Vivint's code asked for, a wrong one refused, the
#      account's cameras listed (the panel and the lock left out);
#   3. two cameras added from the one sign-in: the refresh token alone kept,
#      no RTSP login or password in the database;
#   4. both online from their LAN video (the front door's own stream, the
#      backyard through the panel's proxy), no cloud video asked;
#   5. 20 s soaks in headless Chrome (sub and main, with sound: Opus as
#      G.711), the HD stream stopped after;
#   6. motion with a person and a doorbell's press from PubNub, the privacy
#      switch;
#   7. the RTSP logins turned over (refused, read again), the access token
#      refreshed (the refresh token turned over and stored), Vivint's cloud
#      down with live video going on from the LAN;
#   8. the sign-in revoked (auth_failed), signed in again with the code;
#   9. nothing secret in the hub's log or in the clear in its database,
#      and never a request about the alarm.
# From the repo root:
#   nix develop .#rust -c docs/qa/2026-10-23-vivint-verkada/vivint_qa.sh <out>
set -uo pipefail
OUT=${1:?the output folder}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
PRIV=$ROOT/docs/qa/2026-10-23-vivint-verkada/private/vivint
PORT=19640 UDP=19641 DEV=19642 VIVINT=19600 PANEL=19601 CAMERA=19602
mkdir -p "$OUT" "$PRIV"
rm -rf "$PRIV/hub"
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
fails=0
check() { if [ "$1" = 0 ]; then say "ok: $2"; else say "FAILED: $2"; fails=$((fails + 1)); fi; }
# The fake account's made-up login (camstead_vivint::fake).
EMAIL=owner@example.com PASSWORD=Fake-vivint-pass-1 CODE=246810
FAKE=http://127.0.0.1:$VIVINT
fake() { curl -sS -X "$1" "$FAKE$2"; }

add() { # json body
  curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-
}
signin() { # extra json
  jq -cn --arg e "$EMAIL" --arg p "$PASSWORD" --argjson x "$1" '{preset:"vivint",host:"",username:$e,password:$p} + $x' | add
}
put_password() { # extra json
  jq -cn --arg p "$PASSWORD" --argjson x "$1" '{password:$p} + $x' |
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
until_status() { # camera status seconds
  for _ in $(seq 1 $(($3 * 2))); do [ "$(status_of "$1")" = "$2" ] && return 0; sleep 0.5; done
  return 1
}

(cd "$ROOT/hub" && cargo build -q -p camstead-vivint --features fake --example fake_vivint) || exit 1
# A QA build of the hub: it takes Vivint's address from the environment
# (never a release build).
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --features qa) || exit 1
"$ROOT/hub/target/debug/examples/fake_vivint" --port "$VIVINT" --panel-port "$PANEL" --camera-port "$CAMERA" > "$PRIV/fake.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 40); do curl -s -o /dev/null "$FAKE/_fake/state" && break; sleep 0.25; done
export CAMSTEAD_QA_VIVINT_CLOUD=$FAKE/
start_qa_hub
say "the hub: $(cd "$ROOT" && git log -1 --format='%h') (and the working tree); the fake Vivint cloud on $FAKE, the panel's RTSP on $PANEL, the front door's own on $CAMERA"

say ""
say "### 1. nothing without the opt-in"
r=$(signin '{}')
say "without it: $(jq -c .error <<< "$r")"
[ "$(jq -r .error.code <<< "$r")" = maker_cloud_off ] && [ "$(fake GET /_fake/state | jq '.signIns + .refusedLogins')" = 0 ]
check $? "maker_cloud_off, and nothing sent to Vivint"

say ""
say "### 2. the sign-in and its code"
r=$(signin '{"makerCloud":true}')
say "the password: $(jq -c .error <<< "$r")"
[ "$(jq -r .error.code <<< "$r")" = maker_code_needed ] && [ "$(jq -r .error.details.sentTo <<< "$r")" = "your phone or email" ]
check $? "Vivint texts its code: maker_code_needed"
r=$(signin '{"makerCloud":true,"makerCode":"111111"}')
[ "$(jq -r .error.code <<< "$r")" = maker_code_wrong ]
check $? "a wrong code: maker_code_wrong"
r=$(signin "{\"makerCloud\":true,\"makerCode\":\"$CODE\"}")
say "the code: $(jq -c '.error | {code, device: {kind: .device.kind, name: .device.name, channels: [.device.channels[] | {channel, name, model, detections: .capabilities.detections}]}}' <<< "$r")"
[ "$(jq -r .error.device.kind <<< "$r")" = account ] && [ "$(jq '.error.device.channels | length' <<< "$r")" = 3 ]
check $? "the account's cameras of both systems to choose (the panel and the lock left out)"
say "the fake cloud: $(fake GET /_fake/state | jq -c '{signIns, codesSent, codesRefused, exchanges}')"

say ""
say "### 3. two cameras from the one sign-in"
c=$(signin '{"makerCloud":true,"channel":1}')
door=$(jq -r .id <<< "$c")
[ -n "$door" ] && [ "$door" != null ] || fail "the front door wasn't added: $c"
say "the front door: $(jq -c '{name, brand, model, host, status, cloudVideo, capabilities: {detections: .capabilities.detections, snapshot: .capabilities.snapshot, cloudVideo: .capabilities.cloudVideo}}' <<< "$c")"
y=$(signin '{"makerCloud":true,"channel":2}')
yard=$(jq -r .id <<< "$y")
[ -n "$yard" ] && [ "$yard" != null ] || fail "the backyard wasn't added: $y"
st=$(fake GET /_fake/state)
[ "$(jq -r .cloudVideo <<< "$c")" = null ] && [ "$(jq '.signIns == 1 and .exchanges == 1' <<< "$st")" = true ]
check $? "both added from one sign-in; no video through Vivint's cloud to ask about"
kept=$(sqlite3 "$PRIV/hub/hub.db" "select count(*) from cameras where password like 'vivint1.%'")
extra=$(sqlite3 "$PRIV/hub/hub.db" "select info_json from cameras where id='$door'" | jq -c '.extra')
say "the front door's details: $extra"
[ "$kept" = 2 ] && [ "$(jq '.makerCloud == true and .device == 28' <<< "$extra")" = true ]
check $? "kept: the opt-in and the device; as the password only the refresh token (vivint1.)"

say ""
say "### 4. online from the LAN"
cam=$door wait_online
cam=$yard wait_online
st=$(fake GET /_fake/state)
say "the RTSP servers: panel $(jq -c .panel <<< "$st"), camera $(jq -c .camera <<< "$st")"
[ "$(jq '.camera.plays >= 1 and .panel.plays >= 1' <<< "$st")" = true ]
check $? "the front door from its own stream, the backyard through the panel's proxy, both on the LAN"

say ""
say "### 5. live view, with sound"
cam=$door
for stream in sub main; do
  last=$(soak "$stream" "${SOAK_SECS:-20}")
  say "the front door, $stream, the last second: $(jq -c '{second, frames, size, state, audio: (.audio | {packets, samples, concealed})}' <<< "$last")"
  [ "$(jq '.frames > 50 and .state == "connected" and .audio.packets > 300' <<< "$last")" = true ]
  check $? "the front door's $stream plays from the LAN, with its Opus sound as G.711"
done
cam=$yard
last=$(soak sub "${SOAK_SECS:-20}")
say "the backyard, sub, the last second: $(jq -c '{second, frames, size, state, audio: (.audio | {packets})}' <<< "$last")"
[ "$(jq '.frames > 50 and .state == "connected"' <<< "$last")" = true ]
check $? "the backyard plays through the panel's proxy"
stopped=0
start=$(ms)
for _ in $(seq 1 200); do
  st=$(fake GET /_fake/state)
  [ "$(jq '.camera.playing + .panel.playing' <<< "$st")" = 2 ] && { stopped=1; break; }
  sleep 0.5
done
say "$(( $(ms) - start )) ms after the soaks: panel $(jq -c '.panel | {playing, teardowns}' <<< "$st"), camera $(jq -c '.camera | {playing, teardowns}' <<< "$st")"
[ "$stopped" = 1 ]
check $? "the HD stream stopped once nobody watched (each camera's warm sub stream stays, as any LAN camera's)"

say ""
say "### 6. events from PubNub"
before=$(ms)
fake POST "/_fake/motion/28?person=1"
for _ in $(seq 1 40); do
  ev=$(events_kinds "$door")
  [ "$(jq 'index("motion") != null and index("person") != null' <<< "$ev")" = true ] && break
  sleep 0.5
done
say "the front door's events: $ev, within $(( $(ms) - before )) ms"
[ "$(jq 'index("motion") != null and index("person") != null' <<< "$ev")" = true ]
check $? "motion with a person in view, as events"
before=$(ms)
fake POST /_fake/ding/28
for _ in $(seq 1 40); do
  ev=$(events_kinds "$door")
  [ "$(jq 'index("visitor") != null' <<< "$ev")" = true ] && break
  sleep 0.5
done
say "after the press: $ev, within $(( $(ms) - before )) ms"
[ "$(jq 'index("visitor") != null' <<< "$ev")" = true ]
check $? "the doorbell pressed: a visitor event"
fake POST /_fake/privacy/28/1
until_status "$door" privacy 15
check $? "the privacy switch in Vivint's app: the camera in privacy"
fake POST /_fake/privacy/28/0
cam=$door wait_online

say ""
say "### 7. the logins turned over, the token refreshed, Vivint down"
fake POST /_fake/expire
cam=$door
before=$(fake GET /_fake/state)
stored=$(sqlite3 "$PRIV/hub/hub.db" "select password from cameras where id='$door'")
# Vivint turns the panel's and the camera's RTSP logins over, and the panel
# reboots: every stream reconnects with the login it had.
fake POST /_fake/rotate
fake POST /_fake/drop
last=$(soak sub 8)
st=$(fake GET /_fake/state)
say "a view after the turnover: $(jq -c '{second, frames, state}' <<< "$last"); $(jq -c '{refreshes, panelLogins, refusedByCamera: .camera.refused, refusedByPanel: .panel.refused}' <<< "$st")"
[ "$(jq '(.frames // 0) > 20' <<< "$last")" = true ] &&
  [ "$(jq --argjson b "$before" '.refreshes > $b.refreshes and .panelLogins > $b.panelLogins and (.camera.refused + .panel.refused) > ($b.camera.refused + $b.panel.refused)' <<< "$st")" = true ]
check $? "the RTSP logins turned over: the old ones refused, Vivint's new ones read (and the access token refreshed), the view plays"
now=$(sqlite3 "$PRIV/hub/hub.db" "select password from cameras where id='$door'")
[ "$now" != "$stored" ] && [ "${now#vivint1.}" != "$now" ]
check $? "Vivint's new refresh token stored in place of the old"
fake POST /_fake/down
last=$(soak sub 8)
say "a view with Vivint's cloud down: $(jq -c '{second, frames, state}' <<< "$last")"
[ "$(jq '(.frames // 0) > 20' <<< "$last")" = true ]
check $? "Vivint's cloud down: live video goes on from the LAN"
fake POST /_fake/up

say ""
say "### 8. revoked, signed in again"
fake POST /_fake/revoke
start=$(ms)
until_status "$door" auth_failed 60
check $? "the sign-in revoked: auth_failed (the app says Sign in to Vivint again), after $(( $(ms) - start )) ms"
cam=$door
r=$(put_password '{}')
[ "$(jq -r .error.code <<< "$r")" = maker_code_needed ]
check $? "signing in again: Vivint's code asked for"
r=$(put_password "{\"makerCode\":\"$CODE\"}")
say "with the code: $(jq -c '{status}' <<< "$r")"
cam=$door wait_online
until_status "$yard" online 60
check $? "both cameras of the account online again"

say ""
for secret in "$PASSWORD" "$CODE" vvtok- vvrfr- rtsp- fake-mbc- oauth2_authentication_csrf; do
  n=$(grep -c -F -- "$secret" "$PRIV/hub.log")
  [ "$n" = 0 ] || say "found in the hub's log: a ${#secret}-character secret, $n times"
done
[ "$(grep -c -F -e "$PASSWORD" -e "$CODE" -e vvtok- -e vvrfr- -e rtsp- -e fake-mbc- "$PRIV/hub.log")" = 0 ]
check $? "no password, code, token, RTSP login or event channel in the hub's log"
sqlite3 "$PRIV/hub/hub.db" .dump > "$PRIV/hub.dump"
[ "$(grep -c -F -e "$PASSWORD" -e "$CODE" -e vvtok- -e vvrfr- -e rtsp- -e fake-mbc- "$PRIV/hub.dump")" = 0 ]
check $? "nor in the clear in the hub's database (the refresh token only inside the kept login)"
st=$(fake GET /_fake/state)
say "the fake cloud at the end: $(jq -c '{signIns, codesSent, exchanges, refreshes, staleTokens, pubnubSubscribes, alarmRequests, writes}' <<< "$st")"
[ "$(jq '.alarmRequests == 0 and .writes == 0' <<< "$st")" = true ]
check $? "never a request about the alarm, never a write to Vivint"
hub DELETE "/v1/cameras/$door" > /dev/null
hub DELETE "/v1/cameras/$yard" > /dev/null

say ""
say "failures: $fails"
exit "$fails"
