#!/usr/bin/env bash
# Verkada cameras (ADR 0073), against the fake Verkada API
# (`camstead-verkada`'s `fake_verkada`: the API key's token, the
# organization's cameras two to a page, the streaming token with Verkada's
# limit on live ones, live HLS of 2 s fMP4 segments with a test pattern
# and an AAC tone, thumbnails, /v2/events; it takes no write). No real
# Verkada organization, key or camera. A fresh hub built with `qa`
# (--no-cloud) pointed at the fake with CAMSTEAD_QA_VERKADA_CLOUD, then:
#   1. a wrong key: camera_auth_failed, and not sent again at once;
#   2. the key: the organization's cameras to choose (two pages read);
#   3. two cameras added: the key as their password, no token stored;
#      video through Verkada's cloud not asked yet;
#   4. online from Verkada's events, a thumbnail as the picture, nothing
#      asked of the Streaming API;
#   5. live view refused before the owner's yes (409 cloud_video_off), the
#      console's viewer gets no frame;
#   6. turned on: 20 s soaks in headless Chrome (main and sub, with
#      sound), one streaming token for both; Verkada's stream no longer
#      read once nobody watches;
#   7. motion with a person from Verkada's events;
#   8. the API token and the streaming token lapsing mid-view (made again,
#      the view goes on), Verkada's rate limit (held, then on again);
#   9. the key deleted (auth_failed), a new one given for one camera:
#      both cameras online, both keep the new key;
#  10. nothing secret in the hub's log, no token in its database, no
#      write to Verkada.
# From the repo root:
#   nix develop .#rust -c docs/qa/2026-10-23-vivint-verkada/verkada_qa.sh <out>
set -uo pipefail
OUT=${1:?the output folder}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
PRIV=$ROOT/docs/qa/2026-10-23-vivint-verkada/private/verkada
PORT=19660 UDP=19661 DEV=19662 VERKADA=19620
mkdir -p "$OUT" "$PRIV"
rm -rf "$PRIV/hub"
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
fails=0
check() { if [ "$1" = 0 ]; then say "ok: $2"; else say "FAILED: $2"; fails=$((fails + 1)); fi; }
# The fake organization's made-up id and key (camstead_verkada::fake).
ORG=1f2e3d4c-0000-4000-8000-00000000fa4e KEY=vkd-fake-api-key-1-0123456789abcdef
LOBBY=7c1e0a52-0000-4000-8000-00000000dd01
FAKE=http://127.0.0.1:$VERKADA
fake() { curl -sS -X "$1" "$FAKE$2"; }
state() { fake GET /_fake/state; }

add() { # json body
  curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-
}
signin() { # key extra-json
  jq -cn --arg o "$ORG" --arg k "$1" --argjson x "$2" '{preset:"verkada",host:"",username:$o,password:$k} + $x' | add
}
put_password() { # key
  jq -cn --arg k "$1" '{password:$k}' |
    curl -ksS -X PUT "$API/v1/cameras/$cam/password" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-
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
events_kinds() { hub GET "/v1/events?cameraId=$1" | jq -c '[.events[] | .kind] | unique'; }
status_of() { hub GET "/v1/cameras/$1" | jq -r .status; }
until_status() { # camera status seconds
  for _ in $(seq 1 $(($3 * 2))); do [ "$(status_of "$1")" = "$2" ] && return 0; sleep 0.5; done
  return 1
}

(cd "$ROOT/hub" && cargo build -q -p camstead-verkada --features fake --example fake_verkada) || exit 1
# A QA build of the hub: it takes Verkada's address from the environment
# (never a release build).
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --features qa) || exit 1
"$ROOT/hub/target/debug/examples/fake_verkada" --port "$VERKADA" > "$PRIV/fake.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 40); do curl -s -o /dev/null "$FAKE/_fake/state" && break; sleep 0.25; done
export CAMSTEAD_QA_VERKADA_CLOUD=$FAKE/
start_qa_hub
say "the hub: $(cd "$ROOT" && git log -1 --format='%h') (and the working tree); the fake Verkada API on $FAKE"

say ""
say "### 1. a wrong key"
r=$(signin not-a-verkada-key '{}')
say "a wrong key: $(jq -c '.error | {code}' <<< "$r")"
[ "$(jq -r .error.code <<< "$r")" = camera_auth_failed ] && [ "$(state | jq .refusedKeys)" = 1 ]
check $? "camera_auth_failed, Verkada refused it once"
r=$(signin not-a-verkada-key '{}')
[ "$(jq -r .error.code <<< "$r")" = camera_auth_failed ] && [ "$(state | jq .tokenRequests)" = 1 ]
check $? "the same key again: refused by the hub, not sent to Verkada"

say ""
say "### 2. the key: the organization's cameras"
r=$(signin "$KEY" '{}')
say "the key: $(jq -c '.error | {code, device: {kind: .device.kind, name: .device.name, channels: [.device.channels[] | {channel, name, model, online, cloudVideo: .capabilities.cloudVideo}]}}' <<< "$r")"
[ "$(jq -r .error.device.kind <<< "$r")" = account ] && [ "$(jq '.error.device.channels | length' <<< "$r")" = 3 ] &&
  [ "$(state | jq .devicePages)" = 2 ]
check $? "three cameras to choose, in the order Verkada added them (two pages read)"

say ""
say "### 3. two cameras added"
c=$(signin "$KEY" '{"channel":1}')
lobby=$(jq -r .id <<< "$c")
[ -n "$lobby" ] && [ "$lobby" != null ] || fail "the lobby wasn't added: $c"
say "the lobby: $(jq -c '{name, brand, model, host, status, cloudVideo, capabilities: {detections: .capabilities.detections, audio: .capabilities.audio, cloudVideo: .capabilities.cloudVideo}}' <<< "$c")"
d=$(signin "$KEY" '{"channel":3}')
desk=$(jq -r .id <<< "$d")
[ -n "$desk" ] && [ "$desk" != null ] || fail "the front desk wasn't added: $d"
[ "$(jq -r .cloudVideo <<< "$c")" = ask ] && [ "$(jq -r .capabilities.cloudVideo <<< "$c")" = verkada ]
check $? "video through Verkada's cloud: not asked yet"
kept=$(sqlite3 "$PRIV/hub/hub.db" "select count(*) from cameras where password = '$KEY'")
extra=$(sqlite3 "$PRIV/hub/hub.db" "select info_json from cameras where id='$lobby'" | jq -c '.extra')
say "the lobby's details: $extra"
[ "$kept" = 2 ] && [ "$(jq --arg l "$LOBBY" '.camera == $l and .region == "us"' <<< "$extra")" = true ]
check $? "kept: Verkada's camera id and region; the key as each camera's password"
say "the fake: $(state | jq -c '{tokenRequests, refusedKeys, devicePages}')"

say ""
say "### 4. online, a thumbnail, no video asked"
cam=$lobby wait_online
code=$(curl -ksS -o "$PRIV/snapshot.jpg" -w '%{http_code}' "$API/v1/cameras/$lobby/snapshot" -H "Authorization: Bearer $owner")
st=$(state)
[ "$code" = 200 ] && [ "$(jq '.thumbnails >= 1 and .jwtRequests == 0 and .playlists == 0' <<< "$st")" = true ]
check $? "the lobby online; its picture Verkada's thumbnail (HTTP $code); no streaming token, no playlist"

say ""
say "### 5. no video before the owner says"
cam=$lobby
r=$(hub POST "/v1/cameras/$cam/live" '{"stream":"sub","sdp":"v=0"}')
[ "$(jq -r .error.code <<< "$r")" = cloud_video_off ]
check $? "live view: 409 cloud_video_off"
last=$(soak sub 8)
say "a soak on the console meanwhile, the last second: $(jq -c '{second, frames, state}' <<< "${last:-{\}}")"
[ "$(jq '(.frames // 0) == 0' <<< "${last:-{\}}")" = true ] && [ "$(state | jq '.jwtRequests == 0 and .playlists == 0')" = true ]
check $? "the console's viewer got no frame; nothing asked of the Streaming API"

say ""
say "### 6. turned on: live view through Verkada, with sound"
r=$(hub PUT "/v1/cameras/$lobby/cloud-video" '{"on":true}')
[ "$(jq -r .cloudVideo <<< "$r")" = on ]
check $? "video through Verkada turned on for the lobby"
for stream in main sub; do
  last=$(soak "$stream" "${SOAK_SECS:-20}")
  say "the lobby, $stream, the last second: $(jq -c '{second, frames, size, state, audio: (.audio | {packets, samples, concealed})}' <<< "${last:-{\}}")"
  [ "$(jq '.frames > 50 and .state == "connected" and .audio.packets > 300' <<< "${last:-{\}}")" = true ]
  check $? "the lobby's $stream plays from Verkada's HLS, with its AAC sound"
done
st=$(state)
say "the fake: $(jq -c '{jwtRequests, jwtsRefused, playlists, inits, segments, streams}' <<< "$st")"
[ "$(jq --arg l "$LOBBY" '.jwtRequests == 1 and .jwtsRefused == 0 and .streams["\($l)/high/h264"] > 0 and .streams["\($l)/low/h264"] > 0' <<< "$st")" = true ]
check $? "one streaming token for both; main on high_res, sub on low_res, H.264"
stopped=0
start=$(ms)
for _ in $(seq 1 240); do
  st=$(state)
  [ "$(jq '.active | length' <<< "$st")" = 0 ] && { stopped=1; break; }
  sleep 0.5
done
say "$(( $(ms) - start )) ms after the soaks: active streams $(jq -c .active <<< "$st")"
segs=$(jq .segments <<< "$st")
sleep 5
[ "$stopped" = 1 ] && [ "$(state | jq .segments)" = "$segs" ]
check $? "Verkada's stream no longer read once nobody watches"

say ""
say "### 7. motion with a person"
sleep 2
before=$(ms)
fake POST "/_fake/motion/$LOBBY?objects=person"
ev='[]'
for _ in $(seq 1 60); do
  ev=$(events_kinds "$lobby")
  [ "$(jq 'index("motion") != null and index("person") != null' <<< "$ev")" = true ] && break
  sleep 0.5
done
say "the lobby's events: $ev, within $(( $(ms) - before )) ms"
[ "$(jq 'index("motion") != null and index("person") != null' <<< "$ev")" = true ]
check $? "Verkada's motion event with a person, as motion and person events"

say ""
say "### 8. tokens lapsing, the rate limit"
before=$(state)
fake POST /_fake/expire
cam=$lobby
( sleep 4; fake POST /_fake/expire_jwt ) &
pids+=($!)
last=$(soak sub 14)
st=$(state)
say "a view across both tokens lapsing: $(jq -c '{second, frames, state}' <<< "${last:-{\}}"); $(jq -c '{tokenRequests, staleTokens, jwtRequests, staleJwts}' <<< "$st")"
[ "$(jq '(.frames // 0) > 50' <<< "${last:-{\}}")" = true ] &&
  [ "$(jq --argjson b "$before" '.jwtRequests > $b.jwtRequests and .staleJwts > $b.staleJwts and .tokenRequests > $b.tokenRequests' <<< "$st")" = true ]
check $? "both tokens made again from the key, the view going on"
fake POST /_fake/slow/3
sleep 15
st=$(state)
say "after three 429s: $(jq -c '{rateLimited}' <<< "$st"), the lobby $(status_of "$lobby")"
until_status "$lobby" online 60 && [ "$(jq '.rateLimited >= 1' <<< "$st")" = true ]
check $? "Verkada's rate limit held to, the camera online after"

say ""
say "### 9. the key deleted, a new one given"
fake POST /_fake/revoke
start=$(ms)
until_status "$lobby" auth_failed 90
check $? "the key deleted: auth_failed (the app says Sign in to Verkada again), after $(( $(ms) - start )) ms"
NEW=$(fake POST /_fake/new_key | jq -r .key)
cam=$lobby
r=$(put_password "$NEW")
say "the new key: $(jq -c '{status}' <<< "$r")"
cam=$lobby wait_online
until_status "$desk" online 90
check $? "both cameras of the organization online again"
n=$(sqlite3 "$PRIV/hub/hub.db" "select count(*) from cameras where password = '$NEW'")
[ "$n" = 2 ]
check $? "both keep the new key"
[ "$(hub GET "/v1/cameras/$lobby" | jq -r .cloudVideo)" = on ]
check $? "the owner's answer stays"

say ""
secrets=("$KEY" "$NEW" not-a-verkada-key vktok- vkjwt- eyJfake jwt= x-api-key x-verkada-auth)
for secret in "${secrets[@]}"; do
  n=$(grep -c -F -- "$secret" "$PRIV/hub.log")
  [ "$n" = 0 ] || say "found in the hub's log: a ${#secret}-character secret, $n times"
done
args=()
for secret in "${secrets[@]}"; do args+=(-e "$secret"); done
[ "$(grep -c -F "${args[@]}" "$PRIV/hub.log")" = 0 ]
check $? "no key, token or streaming token in the hub's log"
sqlite3 "$PRIV/hub/hub.db" .dump > "$PRIV/hub.dump"
[ "$(grep -c -F -e vktok- -e vkjwt- -e eyJfake -e not-a-verkada-key "$PRIV/hub.dump")" = 0 ] &&
  [ "$(sqlite3 "$PRIV/hub/hub.db" "select count(*) from cameras where info_json like '%vkd-fake-api-key%'")" = 0 ]
check $? "no token in the hub's database; the key only as the cameras' password"
st=$(state)
say "the fake at the end: $(jq -c '{tokenRequests, refusedKeys, staleTokens, jwtRequests, staleJwts, playlists, segments, thumbnails, eventReads, rateLimited, writes, misplaced}' <<< "$st")"
[ "$(jq '.writes == 0 and .misplaced == 0' <<< "$st")" = true ]
check $? "no write to Verkada; the key and tokens only where Verkada takes them"
hub DELETE "/v1/cameras/$lobby" > /dev/null
hub DELETE "/v1/cameras/$desk" > /dev/null

say ""
say "failures: $fails"
exit "$fails"
