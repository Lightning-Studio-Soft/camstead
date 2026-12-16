#!/usr/bin/env bash
# HomeKit cameras through a fresh hub (ADR 0062), in a network namespace of
# the script's own (`unshare -rn`, a dummy interface qa0 with 10.77.0.1 for
# the hub, .2 and .3 for the fakes): no real HomeKit accessory on the
# a real network can be seen or sent anything. Two fake cameras:
#   A. HAP-python's camera (fake_camera.py; an implementation independent of
#      the hub's), ffmpeg's testsrc2 and a tone (Opus) over SRTP, a motion
#      sensor; found by multicast mDNS (python-zeroconf);
#   B. the hub's own fake (camstead-homekit's fake_hap), a doorbell with a
#      speaker, its responder on the mDNS group too.
# For each: discovery (its id, unpaired), a wrong setup code (refused, sent
# once, held), the right one (A: as the label's QR payload), the pairing
# kept as the camera's password (never the code), online, a snapshot, live
# view in headless Chrome on the hub's console with sound, motion or a ring
# as an event, removal unpairing it; B: talk from a headless viewer (the
# hub's live_probe) through the hub's talk path into the camera's session,
# the tone measured at the fake's speaker. Nothing secret in the hub's log.
# From the repo root:
#   nix develop .#homekit-qa -c docs/qa/2026-10-22-homekit/homekit_qa.sh <out>
set -uo pipefail
OUT=${1:?the output folder}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
HERE=$ROOT/docs/qa/2026-10-22-homekit
PRIV=$HERE/private/run
if [ "${HOMEKIT_QA_INSIDE:-}" != 1 ]; then
  # Built here, where cargo and nix reach the network; the rest inside.
  (cd "$ROOT/hub" && CARGO_INCREMENTAL=0 cargo build -q -p camstead-hub --example live_probe &&
    CARGO_INCREMENTAL=0 cargo build -q -p camstead-homekit --features fake --example fake_hap) || exit 1
  mkdir -p "$OUT" "$PRIV"
  OUT=$(cd "$OUT" && pwd)
  exec unshare -rn env HOMEKIT_QA_INSIDE=1 "$0" "$OUT"
fi

PORT=19743 UDP=19753 DEV=19783
HUB_IP=10.77.0.1 PY_IP=10.77.0.2 RS_IP=10.77.0.3
PY_ID=0E:12:A7:C3:55:F2 RS_ID=0E:12:A7:C3:55:F3 CODE=031-45-154 WRONG=222-33-444
rm -rf "$PRIV"
mkdir -p "$PRIV"
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
fails=0
check() { if [ "$1" = 0 ]; then say "ok: $2"; else say "FAILED: $2"; fails=$((fails + 1)); fi; }

# The namespace's network: loopback, and qa0 with the hub's and the fakes'
# addresses, multicast on (mDNS between them, looped back locally).
ip link set lo up
ip link add qa0 type dummy
for a in $HUB_IP $PY_IP $RS_IP; do ip addr add "$a/24" dev qa0; done
ip link set qa0 multicast on
ip link set qa0 up
ip route add 224.0.0.0/4 dev qa0
say "network namespace: $(ip -br addr show qa0 | tr -s ' ')"
say "routes: $(ip route | tr '\n' ';')"

add() { # json body
  curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-
}
soak() { # stream seconds: headless Chrome on the hub's console; prints the last second's report
  local stream=$1 secs=$2 chrome
  google-chrome-stable --headless=new --no-sandbox --disable-gpu --no-first-run --user-data-dir="$PRIV/chrome-$cam-$stream" \
    --autoplay-policy=no-user-gesture-required \
    "http://127.0.0.1:$DEV/?soak=$stream&seconds=$secs&audio=1&camera=$cam" > "$PRIV/chrome-$cam-$stream.log" 2>&1 &
  chrome=$!
  pids+=($chrome)
  sleep $((secs + 10))
  kill "$chrome" 2> /dev/null
  sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | sed -n 's/.*dev report report=//p' | grep '"soak"' | grep -v '"done"' |
    jq -c --arg s "$stream" --arg c "$cam" 'select(.soak == $s and .camera == $c)' | tail -1
}
live() { # label secs: sub and main, each must play with sound
  local label=$1 secs=$2 stream last
  for stream in sub main; do
    last=$(soak "$stream" "$secs")
    say "$label $stream, the last second: $(jq -c '{second, frames, size, state, audio: (.audio | {packets, samples, concealed})}' <<< "$last")"
    [ "$(jq '.frames > 50 and .state == "connected" and .audio.packets > 300' <<< "$last")" = true ]
    check $? "$label: live view on $stream plays in Chrome, with sound"
  done
}
event_of() { # kind: waits up to 10 s for an event of that kind on $cam
  for _ in $(seq 1 50); do
    hub GET "/v1/events?cameraId=$cam" | jq -e --arg k "$1" '[.events[] | .kind] | index($k) != null' > /dev/null && return 0
    sleep 0.2
  done
  return 1
}
discovered() { # host: the hub's discovery entry for it
  hub GET /v1/discovery | jq -c --arg h "$1" '.devices[] | select(.brand == "homekit" and .host == $h)'
}
stored() { sqlite3 "$PRIV/hub/hub.db" "select password from cameras where id = '$cam'"; }

# --- the fakes and the hub -----------------------------------------------------
python3 -I "$HERE/fake_camera.py" --address $PY_IP --port 51826 --control 18931 \
  --state "$PRIV/hap-python.state" --code $CODE --mac $PY_ID > "$PRIV/hap-python.log" 2>&1 &
pids+=($!)
"$ROOT/hub/target/debug/examples/fake_hap" --bind $RS_IP --port 51827 --mdns $RS_IP:5353 --control 18932 \
  --doorbell --name "Fake Doorbell" --id $RS_ID --code $CODE > "$PRIV/fake_hap.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 60); do grep -q "setup payload" "$PRIV/hap-python.log" && break; sleep 0.5; done
PAYLOAD=$(grep -o 'X-HM://[0-9A-Z]*' "$PRIV/hap-python.log" | head -1)
[ -n "$PAYLOAD" ] || fail "HAP-python's camera didn't start: $(tail -5 "$PRIV/hap-python.log")"
CAMSTEAD_BRAND_SCAN=off RUST_LOG=info,str0m=warn,camstead_homekit=debug "$ROOT/hub/target/debug/camstead-hub" \
  --data-dir "$PRIV/hub" --no-cloud --port "$PORT" --udp-port "$UDP" --dev-http "127.0.0.1:$DEV" run \
  > "$PRIV/hub.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
link=$("$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hub" --port "$PORT" pair 2> /dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
pcode=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(hub POST /v1/pair "{\"code\":\"$pcode\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | jq -r .token)
[ -n "$owner" ] && [ "$owner" != null ] || fail "the owner couldn't pair"
say "the hub: $(cd "$ROOT" && git log -1 --format='%h') with this branch's changes; HAP-python $(python3 -c 'from pyhap.const import __version__ as v; print(v)' 2> /dev/null), $(ffmpeg -version | head -1 | cut -d' ' -f1-3)"

say ""
say "### A. HAP-python's camera"
d=$(discovered $PY_IP)
say "discovered: $d"
[ "$(jq -r .deviceId <<< "$d")" = $PY_ID ] && [ "$(jq -r .paired <<< "$d")" = false ]
check $? "A: found by mDNS with its id, unpaired"
for i in 1 2; do
  r=$(jq -cn --arg h $PY_IP --arg u $PY_ID --arg p $WRONG '{brand:"homekit",host:$h,username:$u,password:$p}' | add)
  say "a wrong code, try $i: $(jq -c .error <<< "$r")"
done
m3=$(grep -c 'Pairing \[2/5\]' "$PRIV/hap-python.log")
[ "$(jq -r .error.code <<< "$r")" = camera_auth_failed ] && [ "$m3" = 1 ]
check $? "A: a wrong code refused, and sent to the camera once ($m3 SRP proofs it checked)"
start=$(ms)
r=$(jq -cn --arg h $PY_IP --arg u $PY_ID --arg p "$PAYLOAD" '{brand:"homekit",host:$h,username:$u,password:$p,name:"Porch"}' | add)
cam=$(jq -r .id <<< "$r")
[ -n "$cam" ] && [ "$cam" != null ] || fail "A wasn't added: $(jq -c .error <<< "$r" 2> /dev/null || echo "$r" | head -c 300)"
say "added with the label's QR payload in $(( $(ms) - start )) ms: $(jq -c '{brand, model, streams: [.streams[] | {id, width, height, fps}], capabilities: {snapshot: .capabilities.snapshot, audio: .capabilities.audio, detections: .capabilities.detections}}' <<< "$r")"
pw=$(stored)
[ "${pw:0:4}" = hk1. ] && [ "${#pw}" -le 128 ] && [ "$(grep -c -F -- "$CODE" <<< "$pw")" = 0 ]
check $? "A: the pairing is kept as the password (${#pw} characters), not the code"
wait_online
check 0 "A: online"
code=$(curl -ksS -o "$PRIV/a_snapshot.jpg" -w '%{http_code}' "$API/v1/cameras/$cam/snapshot" -H "Authorization: Bearer $owner")
size=$(stat -c %s "$PRIV/a_snapshot.jpg" 2> /dev/null || echo 0)
say "snapshot: HTTP $code, $size bytes, $(file -b "$PRIV/a_snapshot.jpg" | cut -c1-40)"
[ "$code" = 200 ] && [ "$size" -gt 1000 ]
check $? "A: a snapshot from /resource"
live A "${SOAK_SECS:-20}"
say "HAP-python saw: $(curl -sS http://$PY_IP:18931/qa/state)"
grep -o 'stream [0-9a-f-]*: .*' "$PRIV/hap-python.log" | sed 's/^stream [0-9a-f-]*: /stream: /' | sort | uniq -c | tee -a "$OUT/qa.txt"
curl -sS -X POST "http://$PY_IP:18931/qa/motion?on=1" > /dev/null
event_of motion
check $? "A: motion from its Motion Sensor events is a hub event"
curl -sS -X POST "http://$PY_IP:18931/qa/motion?on=0" > /dev/null
hub DELETE "/v1/cameras/$cam" > /dev/null
for _ in $(seq 1 20); do [ "$(curl -sS http://$PY_IP:18931/qa/state | jq .clients)" = 0 ] && break; sleep 0.5; done
say "after removal, HAP-python: $(curl -sS http://$PY_IP:18931/qa/state | jq -c '{paired, clients}'); discovery: $(discovered $PY_IP | jq -c '{paired}')"
[ "$(curl -sS http://$PY_IP:18931/qa/state | jq .clients)" = 0 ] && [ "$(discovered $PY_IP | jq -r .paired)" = false ]
check $? "A: removing the camera removed the hub's pairing from it"

say ""
say "### B. the hub's own fake, a doorbell"
d=$(discovered $RS_IP)
say "discovered: $d"
[ "$(jq -r .deviceId <<< "$d")" = $RS_ID ] && [ "$(jq -r .paired <<< "$d")" = false ]
check $? "B: found by mDNS with its id, unpaired"
for i in 1 2; do
  r=$(jq -cn --arg h $RS_IP --arg u $RS_ID --arg p $WRONG '{brand:"homekit",host:$h,username:$u,password:$p}' | add)
done
st=$(curl -sS http://$RS_IP:18932/qa/state)
say "two tries with a wrong code: $(jq -c .error <<< "$r"); the fake saw $(jq -c '{pairSetups, wrongCodes}' <<< "$st")"
[ "$(jq .wrongCodes <<< "$st")" = 1 ]
check $? "B: the wrong code was sent once, then held"
r=$(jq -cn --arg h $RS_IP --arg u $RS_ID --arg p $CODE '{brand:"homekit",host:$h,username:$u,password:$p,name:"Front Door"}' | add)
cam=$(jq -r .id <<< "$r")
[ -n "$cam" ] && [ "$cam" != null ] || fail "B wasn't added: $(jq -c .error <<< "$r" 2> /dev/null || echo "$r" | head -c 300)"
say "added: $(jq -c '{model, detections: .capabilities.detections, audio: .capabilities.audio}' <<< "$r")"
wait_online
check 0 "B: online"
curl -sS -X POST "http://$RS_IP:18932/qa/ring?aid=1" > /dev/null
event_of visitor
check $? "B: a doorbell press is a visitor event"
last=$(soak sub 10)
say "B sub, the last second: $(jq -c '{second, frames, size, state, audio: (.audio | {packets})}' <<< "$last")"
[ "$(jq '.frames > 50 and .state == "connected" and .audio.packets > 200' <<< "$last")" = true ]
check $? "B: live view plays in Chrome, with sound"
say "the fake saw: $(curl -sS http://$RS_IP:18932/qa/state | jq -c '{streamsStarted, streamsNow, framesSent, audioSent, receiverReports, keyframeRequests, snapshots, subscriptions, eventsSent}')"
[ "$(curl -sS http://$RS_IP:18932/qa/state | jq '.receiverReports > 5')" = true ]
check $? "B: the hub sends the camera receiver reports"
# Talk, as the app's Talk button: the viewer plays sub for 12 s and talks a
# 600 Hz tone for 8 of them (Opus at 48 kHz, renewed every 500 ms); the hub
# hands it on at 8 kHz, and the camera's session takes it as Opus at 16 kHz.
before=$(curl -sS http://$RS_IP:18932/qa/state)
probe=$(TALK_HZ=600 TALK_SECS=8 "$ROOT/hub/target/debug/examples/live_probe" "$API" "$owner" "$cam" sub 12 h264 2>&1)
printf '%s\n' "$probe" | sed 's/^/  probe: /' | tee -a "$OUT/qa.txt"
talk_line=$(printf '%s\n' "$probe" | grep '^talk:')
st=$(curl -sS http://$RS_IP:18932/qa/state)
packets=$(jq -n --argjson a "$before" --argjson b "$st" '$b.talkPackets - $a.talkPackets')
hz=$(jq -n --argjson a "$before" --argjson b "$st" \
  'if $b.talkSamples > $a.talkSamples then (($b.talkCycles - $a.talkCycles) * $b.talkRate / ($b.talkSamples - $a.talkSamples) | floor) else 0 end')
say "the fake's speaker: $packets packets, $(jq -c '{talkRate}' <<< "$st"), a $hz Hz tone"
grep -q 'POST 204' <<< "$talk_line" && grep -q 'DELETE 204' <<< "$talk_line" && grep -q ', 0 refused' <<< "$talk_line" &&
  [ "$packets" -ge 350 ] && [ "$hz" -ge 580 ] && [ "$hz" -le 620 ]
check $? "B: talk from the viewer played at the camera's speaker ($packets packets, $hz Hz)"
sleep 2
n=$(curl -sS http://$RS_IP:18932/qa/state | jq .talkPackets)
sleep 2
[ "$(curl -sS http://$RS_IP:18932/qa/state | jq .talkPackets)" = "$n" ]
check $? "B: nothing reaches the speaker after the talk ends"
hub DELETE "/v1/cameras/$cam" > /dev/null
st=$(curl -sS http://$RS_IP:18932/qa/state)
say "after removal: $(jq -c '{controllers, removals}' <<< "$st")"
[ "$(jq .controllers <<< "$st")" = 0 ] && [ "$(jq .removals <<< "$st")" = 1 ]
check $? "B: removing the camera removed the hub's pairing from it"

say ""
for secret in "$CODE" "${CODE//-/}" "$WRONG" hk1.; do
  n=$(grep -c -F -- "$secret" "$PRIV/hub.log")
  [ "$n" = 0 ] || say "found in the hub's log: a ${#secret}-character secret, $n times"
done
[ "$(grep -c -F -e "$CODE" -e "${CODE//-/}" -e "$WRONG" -e hk1. "$PRIV/hub.log")" = 0 ]
check $? "no setup code or kept pairing in the hub's log"
say "sound: $(sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -o 'camstead_homekit::stream.*fps.*' | sed 's/camstead_homekit::stream: //' | sort | uniq -c | head -4 | tr -s ' ')"

say ""
say "failures: $fails"
exit "$fails"
