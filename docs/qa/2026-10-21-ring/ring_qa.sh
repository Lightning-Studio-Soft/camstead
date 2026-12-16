#!/usr/bin/env bash
# Ring through its cloud (ADR 0061), against the fake Ring cloud
# (`camstead-ring`'s `fake_ring`: Ring's OAuth with the two-step code, the
# device list, snapshots, the event history, the live-view ticket and the
# signalling WebSocket with a str0m test-pattern sender). No real Ring
# account, no real device, no siren. A fresh hub built with `qa` (--no-cloud)
# pointed at the fake with CAMSTEAD_QA_RING_CLOUD, then:
#   1. sign in through POST /v1/cameras: Ring's code asked for, a wrong
#      code refused, the account's devices listed (kind account);
#   2. the doorbell added; only Ring's refresh token kept, never the
#      account's password;
#   3. live view refused before the owner's yes (the API's 409 and a
#      headless Chrome soak on the hub's console that gets no frame; the
#      fake handed out no ticket);
#   4. "Not now", then on: 20 s soaks of sub and main with sound;
#   5. Ring's session ended soon after the soak;
#   6. two-way talk through the hub's talk path: a headless WebRTC viewer
#      (the hub's `live_probe`, str0m) asks for the speaker and sends a
#      600 Hz tone as Opus for 8 s, as the app's Talk button does; the
#      fake's media server hears it in Ring's session (the speaker turned
#      on and off with `camera_options`), and what it played, decoded to a
#      WAV, is checked to be that tone; nothing after the stop; Ring's
#      session ends after, as without talk;
#   7. a ding and a person as hub events;
#   8. the token turned over (the newest stored), revoked ("Sign in to Ring
#      again": auth_failed), and signed in again with a new code;
#   9. nothing secret in the hub's log.
# From the repo root:
#   nix develop .#rust -c docs/qa/2026-10-21-ring/ring_qa.sh <out>
set -uo pipefail
OUT=${1:?the output folder}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
PRIV=$ROOT/docs/qa/2026-10-21-ring/private/run
PORT=19643 UDP=19653 DEV=19683 RING=19700
mkdir -p "$OUT" "$PRIV"
rm -rf "$PRIV/hub"
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
fails=0
check() { if [ "$1" = 0 ]; then say "ok: $2"; else say "FAILED: $2"; fails=$((fails + 1)); fi; }
# The fake account's made-up login (camstead_ring::fake::Options).
EMAIL=owner@example.com PASS=Fake-ring-pass-1 CODE=123456 DOORBELL=30
FAKE=http://127.0.0.1:$RING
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

(cd "$ROOT/hub" && cargo build -q -p camstead-ring --features fake --example fake_ring) || exit 1
# A QA build of the hub: it takes Ring's address from the environment
# (never a release build). lib.sh's start_hub builds without it, so the
# hub starts here.
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --features qa) || exit 1
# The headless viewer that talks (step 6).
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --features qa --example live_probe) || exit 1
"$ROOT/hub/target/debug/examples/fake_ring" --port "$RING" > "$PRIV/fake.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 40); do curl -s -o /dev/null "$FAKE/_fake/state" && break; sleep 0.25; done
export CAMSTEAD_QA_RING_CLOUD=$FAKE/
start_qa_hub
say "the hub: $(cd "$ROOT" && git log -1 --format='%h'); the fake Ring cloud on $FAKE"

say ""
say "### 1. sign in"
r=$(jq -cn --arg e "$EMAIL" --arg p "$PASS" '{preset:"ring",host:"",username:$e,password:$p}' | add)
say "email and password: $(jq -c .error <<< "$r" | sed "s/$PASS//g")"
[ "$(jq -r .error.code <<< "$r")" = maker_code_needed ] && [ "$(jq -r .error.details.sentTo <<< "$r")" = "***00" ]
check $? "Ring asked for its code (sent to ***00)"
r=$(jq -cn --arg e "$EMAIL" --arg p "$PASS" '{preset:"ring",host:"",username:$e,password:$p,makerCode:"000000"}' | add)
[ "$(jq -r .error.code <<< "$r")" = maker_code_wrong ]
check $? "a wrong code: maker_code_wrong"
r=$(jq -cn --arg e "$EMAIL" --arg p "$PASS" --arg c "$CODE" '{preset:"ring",host:"",username:$e,password:$p,makerCode:$c}' | add)
say "with the code: $(jq -c '.error | {code, device: {kind: .device.kind, name: .device.name, channels: [.device.channels[] | {channel, name, model, online}]}}' <<< "$r")"
[ "$(jq -r .error.device.kind <<< "$r")" = account ] && [ "$(jq '.error.device.channels | length' <<< "$r")" = 2 ]
check $? "the account's cameras and doorbells, to choose"

say ""
say "### 2. the doorbell"
start=$(ms)
c=$(jq -cn --arg e "$EMAIL" --arg p "$PASS" '{brand:"ring",host:"",username:$e,password:$p,channel:1,name:"Front Door"}' | add)
cam=$(jq -r .id <<< "$c")
[ -n "$cam" ] && [ "$cam" != null ] || fail "the doorbell wasn't added: $c"
say "added in $(( $(ms) - start )) ms: $(jq -c '{brand, model, host, status, cloudVideo, capabilities: {cloudVideo: .capabilities.cloudVideo, detections: .capabilities.detections, battery: .capabilities.battery, talk: .capabilities.talk}}' <<< "$c")"
[ "$(jq -r .cloudVideo <<< "$c")" = ask ]
check $? "video through Ring: not asked yet (ask)"
[ "$(jq -r .capabilities.talk <<< "$c")" = true ]
check $? "talk: the doorbell's speaker, through Ring's session"
stored=$(sqlite3 "$PRIV/hub/hub.db" "select count(*) from cameras where id = '$cam' and password = '$PASS'")
[ "$stored" = 0 ] && [ "$(fake GET /_fake/state | jq .codesSent)" = 1 ]
check $? "the account's password isn't kept (Ring's refresh token is), and one code for the whole add"
wait_online
code=$(curl -ksS -o "$PRIV/snapshot.jpg" -w '%{http_code}' "$API/v1/cameras/$cam/snapshot" -H "Authorization: Bearer $owner")
[ "$code" = 200 ]
check $? "a snapshot from Ring's cloud (HTTP $code)"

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
say "the fake cloud: $(jq -c '{tickets, liveViews}' <<< "$st")"
[ "$(jq '.tickets == 0 and .liveViews == 0' <<< "$st")" = true ]
check $? "no live-view ticket asked of Ring"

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
  [ "$(jq '.frames > 50 and .state == "connected" and .audio.packets > 500' <<< "$last")" = true ]
  check $? "live view on $stream plays through Ring's session, with sound"
done

say ""
say "### 5. Ring's session ends when nobody watches"
# Chrome was killed, not closed: the hub drops its viewer once WebRTC
# says it's gone, then its stream 5 s later, then Ring's session.
ended=0
start=$(ms)
for _ in $(seq 1 240); do
  st=$(fake GET /_fake/state)
  [ "$(jq .liveNow <<< "$st")" = 0 ] && { ended=1; break; }
  sleep 0.5
done
say "the fake cloud, $(( $(ms) - start )) ms after the last soak: $(jq -c '{liveViews, liveNow, liveEnded, activated, framesSent}' <<< "$st")"
[ "$ended" = 1 ]
check $? "no Ring session left once the soaks ended"

say ""
say "### 6. two-way talk"
fake POST /_fake/talk/clear
views=$(fake GET /_fake/state | jq .liveViews)
# The viewer plays sub for 12 s and talks for 8 of them: Opus, 20 ms a
# packet, the speaker renewed every 500 ms, then let go.
probe=$(TALK_HZ=600 TALK_SECS=8 "$ROOT/hub/target/debug/examples/live_probe" "$API" "$owner" "$cam" sub 12 h264 2>&1)
printf '%s\n' "$probe" | sed 's/^/  probe: /' | tee -a "$OUT/qa.txt"
talk_line=$(printf '%s\n' "$probe" | grep '^talk:')
frames_sent=$(sed -n 's/.*; \([0-9]*\) Opus frames of a.*/\1/p' <<< "$talk_line")
grep -q 'POST 204' <<< "$talk_line" && grep -q 'DELETE 204' <<< "$talk_line" && [ "${frames_sent:-0}" -ge 380 ] &&
  grep -q ', 0 refused' <<< "$talk_line"
check $? "the hub gave the viewer the speaker (204), took its renewals and let go (204); ${frames_sent:-0} Opus frames sent"
sleep 1
st=$(fake GET /_fake/state)
say "the fake's media server: $(jq -c '{liveViews, liveNow, speakerChanges, speakerOn, talkCodec, talkPackets, talkPacketsMuted, talkSamples, cameraOptionsRefused}' <<< "$st")"
[ "$(jq -c .speakerChanges <<< "$st")" = '[true,false]' ] && [ "$(jq .speakerOn <<< "$st")" = false ] &&
  [ "$(jq .cameraOptionsRefused <<< "$st")" = 0 ]
check $? "Ring's speaker: camera_options turned it on, then off, in the viewer's session"
[ "$(jq -r .talkCodec <<< "$st")" = opus ] && [ "$(jq '.talkPackets >= 370 and .talkPacketsMuted <= 2' <<< "$st")" = true ] &&
  [ "$(jq .liveViews <<< "$st")" = $((views + 1)) ]
check $? "the talk went into Ring's one session as Opus ($(jq .talkPackets <<< "$st") packets)"
curl -sS "$FAKE/_fake/talk.wav" -o "$PRIV/talk.wav"
say "what the speaker played: $(ffprobe -v error -show_entries stream=codec_name,sample_rate,channels:format=duration -of compact=p=0:nk=0 "$PRIV/talk.wav" | tr '\n' ' ')"
# The strongest tone from 100 Hz to 3.5 kHz (Goertzel, 50 Hz steps), and
# its share of the sound, after the codec's first 200 ms.
tone=$(python3 - "$PRIV/talk.wav" << 'EOF'
import math, struct, sys, wave
w = wave.open(sys.argv[1])
rate, n = w.getframerate(), w.getnframes()
pcm = struct.unpack(f"<{n}h", w.readframes(n))[rate // 5:]
pcm = pcm[len(pcm) // 2 - rate // 2: len(pcm) // 2 + rate // 2]  # the middle second
total = sum(x * x for x in pcm) / len(pcm)
best = (0, 0.0)
for f in range(100, 3501, 50):
    c = 2 * math.cos(2 * math.pi * f / rate)
    s1 = s2 = 0.0
    for x in pcm:
        s1, s2 = x + c * s1 - s2, s1
    p = (s1 * s1 + s2 * s2 - c * s1 * s2) * 2 / len(pcm) ** 2
    if p > best[1]:
        best = (f, p)
print(best[0], round(best[1] / total, 3) if total else 0, round(math.sqrt(total)))
EOF
)
read -r hz share rms <<< "$tone"
say "the tone out: $hz Hz, $share of the sound (RMS $rms)"
[ "$hz" = 600 ] && awk -v s="$share" 'BEGIN { exit !(s > 0.7) }'
check $? "a 600 Hz tone in, the same tone out of Ring's speaker"
n=$(fake GET /_fake/state | jq .talkPackets)
sleep 2
[ "$(fake GET /_fake/state | jq .talkPackets)" = "$n" ]
check $? "nothing sent after the stop"
say "the hub's log: $(sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -o -e 'talking into Ring.s session.*' -e "Ring's speaker.*" -e 'talk closed.*' | tr '\n' ';')"
ended=0
for _ in $(seq 1 120); do
  [ "$(fake GET /_fake/state | jq .liveNow)" = 0 ] && { ended=1; break; }
  sleep 0.5
done
[ "$ended" = 1 ]
check $? "Ring's session ended after the talk, as without it"

say ""
say "### 7. a ding and a person"
before=$(ms)
fake POST "/_fake/ding/$DOORBELL"
sleep 1
fake POST "/_fake/motion/$DOORBELL?person=1"
for _ in $(seq 1 40); do
  ev=$(hub GET "/v1/events?cameraId=$cam" | jq -c '[.events[] | .kind] | unique')
  [ "$(jq 'index("visitor") != null and index("person") != null' <<< "$ev")" = true ] && break
  sleep 0.5
done
say "events: $ev, the first within $(( $(ms) - before )) ms"
[ "$(jq 'index("visitor") != null and index("person") != null' <<< "$ev")" = true ]
check $? "the ding as a visitor event, the motion as a person"

say ""
say "### 8. the token: turned over, revoked, signed in again"
h1=$(stored_login_hash)
fake POST /_fake/expire
curl -ksS -o /dev/null "$API/v1/cameras/$cam/snapshot?stream=main" -H "Authorization: Bearer $owner"
for _ in $(seq 1 20); do [ "$(stored_login_hash)" != "$h1" ] && break; sleep 0.5; done
[ "$(stored_login_hash)" != "$h1" ]
check $? "Ring turned the token over; the hub stored the newest"
fake POST /_fake/revoke
for _ in $(seq 1 60); do [ "$(hub GET "/v1/cameras/$cam" | jq -r .status)" = auth_failed ] && break; sleep 0.5; done
[ "$(hub GET "/v1/cameras/$cam" | jq -r .status)" = auth_failed ]
check $? "revoked: auth_failed (the app says Sign in to Ring again)"
r=$(jq -cn --arg p "$PASS" '{password:$p}' | curl -ksS -X PUT "$API/v1/cameras/$cam/password" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-)
[ "$(jq -r .error.code <<< "$r")" = maker_code_needed ]
check $? "signing in again: Ring's code asked for"
r=$(jq -cn --arg p "$PASS" --arg c "$CODE" '{password:$p,makerCode:$c}' | curl -ksS -X PUT "$API/v1/cameras/$cam/password" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-)
wait_online
check $? "signed in again: online"

say ""
for secret in "$PASS" "$CODE" fake-rt- fake-at- fake-ticket-; do
  n=$(grep -c -F -- "$secret" "$PRIV/hub.log")
  [ "$n" = 0 ] || say "found in the hub's log: a ${#secret}-character secret, $n times"
done
[ "$(grep -c -F -e "$PASS" -e "$CODE" -e fake-rt- -e fake-at- -e fake-ticket- "$PRIV/hub.log")" = 0 ]
check $? "no password, code, token or ticket in the hub's log"
hub DELETE "/v1/cameras/$cam" > /dev/null

say ""
say "failures: $fails"
exit "$fails"
