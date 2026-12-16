#!/usr/bin/env bash
# Ivideon cameras (ADR 0101), against the fake Ivideon (`camstead-ivideon`'s
# `fake_ivideon`: the token endpoint's password grant and refresh for the
# web app's client, the account's servers and cameras, the live stream as
# fMP4 over a WebSocket with a test pattern and an AAC tone, previews). No
# real Ivideon account, token or camera. A fresh hub built with `qa`
# (--no-cloud) pointed at the fake with CAMSTEAD_QA_IVIDEON_CLOUD, then:
#   1. a wrong password: camera_auth_failed, and not sent again at once;
#   2. the password: the account's cameras to choose;
#   3. two cameras added: one sign-in, a kept login as their password (not
#      the password), video through Ivideon not asked yet;
#   4. online, Ivideon's live preview as the picture, no live stream asked;
#   5. live view refused before the owner's yes (409 cloud_video_off), the
#      console's viewer gets no frame;
#   6. turned on: 20 s soaks in headless Chrome (main and sub, with
#      sound), one live stream for both, the account's token on it;
#      Ivideon's stream ended once nobody watches;
#   7. the sign-in revoked (auth_failed), the password given again for one
#      camera: both cameras online, both keep the new login;
#   8. nothing secret in the hub's log or in the clear in its database.
# From the repo root:
#   nix develop .#rust -c docs/qa/2026-10-23-ivideon/ivideon_qa.sh <out>
set -uo pipefail
OUT=${1:?the output folder}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
PRIV=$ROOT/docs/qa/2026-10-23-ivideon/private/ivideon
PORT=20365 UDP=20366 DEV=20367 IVIDEON=20350
mkdir -p "$OUT" "$PRIV"
rm -rf "$PRIV/hub"
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
fails=0
check() { if [ "$1" = 0 ]; then say "ok: $2"; else say "FAILED: $2"; fails=$((fails + 1)); fi; }
# The fake account's made-up login (camstead_ivideon::fake).
EMAIL=owner@example.com PASS=Fake-ivideon-pass-1 WRONG=not-the-ivideon-password
FAKE=http://127.0.0.1:$IVIDEON
fake() { curl -sS -X "$1" "$FAKE$2"; }
state() { fake GET /_fake/state; }

add() { # json body
  curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-
}
signin() { # password extra-json
  jq -cn --arg e "$EMAIL" --arg p "$1" --argjson x "$2" '{preset:"ivideon",host:"",username:$e,password:$p} + $x' | add
}
put_password() { # camera password
  jq -cn --arg p "$2" '{password:$p}' |
    curl -ksS -X PUT "$API/v1/cameras/$1/password" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-
}
soak() { # stream seconds: headless Chrome on the hub's console; prints the last second's report
  local stream=$1 secs=$2 chrome
  google-chrome-stable --headless=new --disable-gpu --no-first-run --user-data-dir="$PRIV/chrome-$stream-$(ms)" \
    --autoplay-policy=no-user-gesture-required \
    "http://127.0.0.1:$DEV/?soak=$stream&seconds=$secs&audio=1&camera=$cam" > "$PRIV/chrome-$stream.log" 2>&1 &
  chrome=$!
  pids+=($chrome)
  sleep $((secs + 12))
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
status_of() { hub GET "/v1/cameras/$1" | jq -r .status; }
until_status() { # camera status seconds
  for _ in $(seq 1 $(($3 * 2))); do [ "$(status_of "$1")" = "$2" ] && return 0; sleep 0.5; done
  return 1
}
stored() { sqlite3 "$PRIV/hub/hub.db" "select password from cameras where id='$1'"; }

(cd "$ROOT/hub" && cargo build -q -p camstead-ivideon --features fake --example fake_ivideon) || exit 1
# A QA build of the hub: it takes Ivideon's address from the environment
# (never a release build).
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --features qa) || exit 1
"$ROOT/hub/target/debug/examples/fake_ivideon" --port "$IVIDEON" > "$PRIV/fake.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 40); do curl -s -o /dev/null "$FAKE/_fake/state" && break; sleep 0.25; done
export CAMSTEAD_QA_IVIDEON_CLOUD=$FAKE/
start_qa_hub
say "the hub: $(cd "$ROOT" && git log -1 --format='%h') (and the working tree); the fake Ivideon on $FAKE"

say ""
say "### 1. a wrong password"
r=$(signin "$WRONG" '{}')
say "a wrong password: $(jq -c '.error | {code}' <<< "$r")"
[ "$(jq -r .error.code <<< "$r")" = camera_auth_failed ] && [ "$(state | jq .refusedLogins)" = 1 ]
check $? "camera_auth_failed, Ivideon refused it once"
r=$(signin "$WRONG" '{}')
[ "$(jq -r .error.code <<< "$r")" = camera_auth_failed ] && [ "$(state | jq '.refusedLogins + .logins')" = 1 ]
check $? "the same password again: refused by the hub, not sent to Ivideon"

say ""
say "### 2. the password: the account's cameras"
r=$(signin "$PASS" '{}')
say "the password: $(jq -c '.error | {code, device: {kind: .device.kind, name: .device.name, channels: [.device.channels[] | {channel, name, model, online, audio: .capabilities.audio, cloudVideo: .capabilities.cloudVideo}]}}' <<< "$r")"
[ "$(jq -r .error.device.kind <<< "$r")" = account ] && [ "$(jq '.error.device.channels | length' <<< "$r")" = 3 ] &&
  [ "$(jq '.error.device.channels[2].online' <<< "$r")" = false ]
check $? "three cameras to choose, the porch offline"

say ""
say "### 3. two cameras added"
c=$(signin "$PASS" '{"channel":1}')
shop=$(jq -r .id <<< "$c")
[ -n "$shop" ] && [ "$shop" != null ] || fail "the shop floor wasn't added: $c"
say "the shop floor: $(jq -c '{name, brand, model, host, status, cloudVideo, capabilities: {audio: .capabilities.audio, snapshot: .capabilities.snapshot, cloudVideo: .capabilities.cloudVideo}}' <<< "$c")"
d=$(signin "$PASS" '{"channel":2}')
back=$(jq -r .id <<< "$d")
[ -n "$back" ] && [ "$back" != null ] || fail "the back room wasn't added: $d"
[ "$(jq -r .cloudVideo <<< "$c")" = ask ] && [ "$(jq -r .capabilities.cloudVideo <<< "$c")" = ivideon ]
check $? "video through Ivideon's cloud: not asked yet"
kept=$(stored "$shop")
extra=$(sqlite3 "$PRIV/hub/hub.db" "select info_json from cameras where id='$shop'" | jq -c '.extra')
say "the shop floor's details: $extra; its password: ${kept:0:4}… (${#kept} characters)"
[ "${kept:0:4}" = iv1. ] && [ "$kept" != "$PASS" ] && [ "$(stored "$back")" = "$kept" ] &&
  [ "$(jq '.camera == "100-fakeshop0001:0"' <<< "$extra")" = true ] && [ "$(state | jq .logins)" = 1 ]
check $? "one sign-in for both; kept: Ivideon's camera id, and a login (iv1.) as each camera's password, never the account's password"

say ""
say "### 4. online, a preview, no video asked"
cam=$shop wait_online
code=$(curl -ksS -o "$PRIV/snapshot.jpg" -w '%{http_code}' "$API/v1/cameras/$shop/snapshot" -H "Authorization: Bearer $owner")
st=$(state)
[ "$code" = 200 ] && [ "$(jq '.previews >= 1 and (.streamsAsked | length) == 0' <<< "$st")" = true ]
check $? "the shop floor online; its picture Ivideon's live preview (HTTP $code); no live stream asked"

say ""
say "### 5. no video before the owner says"
cam=$shop
r=$(hub POST "/v1/cameras/$cam/live" '{"stream":"sub","sdp":"v=0"}')
[ "$(jq -r .error.code <<< "$r")" = cloud_video_off ]
check $? "live view: 409 cloud_video_off"
last=$(soak sub 8)
say "a soak on the console meanwhile, the last second: $(jq -c '{second, frames, state}' <<< "${last:-{\}}")"
[ "$(jq '(.frames // 0) == 0' <<< "${last:-{\}}")" = true ] && [ "$(state | jq '(.streamsAsked | length) == 0 and .streamsOpen == 0')" = true ]
check $? "the console's viewer got no frame; nothing asked of Ivideon's live stream"

say ""
say "### 6. turned on: live view through Ivideon, with sound"
r=$(hub PUT "/v1/cameras/$shop/cloud-video" '{"on":true}')
[ "$(jq -r .cloudVideo <<< "$r")" = on ]
check $? "video through Ivideon turned on for the shop floor"
for stream in main sub; do
  last=$(soak "$stream" "${SOAK_SECS:-20}")
  say "the shop floor, $stream, the last second: $(jq -c '{second, frames, size, state, audio: (.audio | {packets, samples, concealed})}' <<< "${last:-{\}}")"
  [ "$(jq '.frames > 50 and .state == "connected" and .audio.packets > 300' <<< "${last:-{\}}")" = true ]
  check $? "the shop floor's $stream plays from Ivideon's live stream (fMP4 over its WebSocket), with its AAC sound"
done
st=$(state)
say "the fake: $(jq -c '{streamsAsked, tokenInUrl, streamsOpen, streamsNow, streamsEnded, framesSent, soundSent}' <<< "$st")"
[ "$(jq '.tokenInUrl >= 1 and .streamsAsked["100-fakeshop0001:0"] >= 1 and .framesSent > 200 and .soundSent > 100' <<< "$st")" = true ]
check $? "the account's token on Ivideon's live stream; frames and sound sent"
stopped=0
start=$(ms)
for _ in $(seq 1 240); do
  st=$(state)
  [ "$(jq '.streamsNow' <<< "$st")" = 0 ] && { stopped=1; break; }
  sleep 0.5
done
say "$(( $(ms) - start )) ms after the soaks: $(jq -c '{streamsOpen, streamsNow, streamsEnded}' <<< "$st")"
[ "$stopped" = 1 ] && [ "$(jq '.streamsEnded >= 1 and .streamsEnded == .streamsOpen' <<< "$st")" = true ]
check $? "Ivideon's live stream ended once nobody watches"

say ""
say "### 7. the sign-in revoked, the password again"
fake POST /_fake/revoke
start=$(ms)
until_status "$shop" auth_failed 90
check $? "revoked: auth_failed (the app says Sign in to Ivideon again), after $(( $(ms) - start )) ms"
r=$(put_password "$shop" "$PASS")
say "the password again: $(jq -c '{status}' <<< "$r")"
cam=$shop wait_online
until_status "$back" online 90
check $? "both cameras of the account online again"
renewed=$(stored "$shop")
[ "${renewed:0:4}" = iv1. ] && [ "$renewed" != "$kept" ] && [ "$(stored "$back")" = "$renewed" ]
check $? "both keep the new login"
[ "$(hub GET "/v1/cameras/$shop" | jq -r .cloudVideo)" = on ]
check $? "the owner's answer stays"

say ""
secrets=("$PASS" "$WRONG" fakeivat- fakeivrt- fakeivws access_token= refresh_token "$kept" "$renewed")
for secret in "${secrets[@]}"; do
  n=$(grep -c -F -- "$secret" "$PRIV/hub.log")
  [ "$n" = 0 ] || say "found in the hub's log: a ${#secret}-character secret, $n times"
done
args=()
for secret in "${secrets[@]}"; do args+=(-e "$secret"); done
[ "$(grep -c -F "${args[@]}" "$PRIV/hub.log")" = 0 ]
check $? "no password, token, stream key or kept login in the hub's log"
sqlite3 "$PRIV/hub/hub.db" .dump > "$PRIV/hub.dump"
[ "$(grep -c -F -e fakeivat- -e fakeivrt- -e fakeivws -e "$PASS" -e "$WRONG" "$PRIV/hub.dump")" = 0 ]
check $? "no password, token or stream key in the clear in the hub's database"
st=$(state)
say "the fake at the end: $(jq -c '{logins, refusedLogins, wrongClient, refreshes, refusedRefreshes, staleTokens, lists, previews, streamsOpen, streamsEnded}' <<< "$st")"
[ "$(jq '.wrongClient == 0' <<< "$st")" = true ]
check $? "only the web app's client at Ivideon's token endpoint"
hub DELETE "/v1/cameras/$shop" > /dev/null
hub DELETE "/v1/cameras/$back" > /dev/null

say ""
say "failures: $fails"
exit "$fails"
