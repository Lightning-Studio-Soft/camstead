#!/usr/bin/env bash
# Roborock vacuums' cameras (ADR 0094), end to end on this machine, from
# the repo root:
#   nix develop .#rust -c docs/qa/2026-10-23-more-sources/roborock_qa.sh <out>
#
# No account or vacuum: camstead-roborock's fake (`fake_roborock`: the
# cloud's sign-in with its emailed code, the home's vacuums behind Hawk,
# an MQTT broker over TLS behind its own authority, the vacuums' camera
# commands, the cloudkeys test pattern and an Opus tone over WebRTC). A
# fresh hub built with `--features qa` (CAMSTEAD_QA_ROBOROCK_CLOUD, _CA):
# nothing sent without the opt-in, the code (a wrong one refused), the
# account's vacuums as channels, the one without a camera refused, a
# wrong pattern sent once, the camera added with its pattern, online from
# the broker, its camera off while nobody watches, a 20 s soak with sound
# in headless Chrome, only home-network candidates, the camera stopped
# after, only the camera's commands ever sent (never a move), nothing
# secret in the log or database. No events: the camera has none.
#
# Ports: the cloud 20040, its broker 20041, hub 20045 (UDP 20046,
# console 20047).
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
QA=$ROOT/docs/qa/2026-10-23-more-sources
PRIV=$QA/private/roborock
rm -rf "$PRIV"
mkdir -p "$PRIV" "$OUT"
OUT=$(cd "$OUT" && pwd)
CLOUD=20040 BROKER=20041 PORT=20045 UDP=20046 DEV=20047
export CARGO_INCREMENTAL=0 CAMSTEAD_BRAND_SCAN=off
QA_TXT=roborock.txt
# shellcheck source=../2026-10-23-bridges/lib.sh
. "$ROOT/docs/qa/2026-10-23-bridges/lib.sh"
say "Roborock QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80) (and the working tree)"
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --features qa --bin camstead-hub &&
  cargo build -q -p camstead-roborock --features fake --example fake_roborock) || exit 1

"$ROOT/hub/target/debug/examples/fake_roborock" --port "$CLOUD" --broker-port "$BROKER" --ca-out "$PRIV/ca.pem" > "$PRIV/fake.log" 2>&1 &
pids+=($!)
sleep 2
export CAMSTEAD_QA_ROBOROCK_CLOUD=http://127.0.0.1:$CLOUD CAMSTEAD_QA_ROBOROCK_CA=$PRIV/ca.pem
HUB_LOG=info,str0m=warn,camstead_roborock=debug start_hub
EMAIL=owner@example.com
add_with() { add "$(jq -cn --arg e "$EMAIL" --arg p "$1" --argjson extra "$2" '{preset:"roborock", host:"", username:$e, password:$p} + $extra')"; }
r=$(add_with "" '{}')
say "without the opt-in: $(jq -c .error <<< "$r")"
check "nothing sent without the opt-in (maker_cloud_off)" test "$(jq -r .error.code <<< "$r")" = maker_cloud_off
r=$(add_with "" '{"makerCloud":true}')
say "with it: $(jq -c .error <<< "$r")"
check "Roborock emails its code (maker_code_needed, the address masked)" \
  test "$(jq -r '.error.code + " " + ((.error.details.sentTo // "") | contains("owner") | tostring)' <<< "$r")" = "maker_code_needed false"
r=$(add_with "" '{"makerCloud":true,"makerCode":"000000"}')
check "a wrong code is refused (maker_code_wrong)" test "$(jq -r .error.code <<< "$r")" = maker_code_wrong
add_with "" '{"makerCloud":true}' > /dev/null
r=$(add_with "" '{"makerCloud":true,"makerCode":"123456"}')
say "the account's vacuums: $(jq -c '.error.device | {kind, channels: [.channels[] | {channel, name, model}]}' <<< "$r")"
check "the code signs in: three vacuums as channels" test "$(jq -r '.error.code + " " + (.error.device.channels | length | tostring)' <<< "$r")" = "choose_channel 3"
brand() { add "$(jq -cn --arg e "$EMAIL" --arg p "$1" --argjson c "$2" '{brand:"roborock", host:"", username:$e, password:$p, makerCloud:true, channel:$c}')"; }
r=$(brand "" 1)
say "the Q7+ (no camera): $(jq -c .error <<< "$r")"
check "a vacuum without a camera is refused" test "$(jq -r .error.code <<< "$r")" != null
for try in 1 2; do
  say "a wrong pattern, try $try: $(brand 9876 0 | jq -c .error)"
done
cam=$(brand 1235 0)
say "added: $(jq -c 'if .error then {error} else {name, model, brand, host, streams: [.streams[] | {id, codec}], audio: .capabilities.audio} end' <<< "$cam")"
id=$(jq -r .id <<< "$cam")
check "the S7 MaxV added with its pattern" test "$(jq -r '.name + " / " + .model' <<< "$cam")" = "Downstairs / Roborock S7 MaxV"
check "it came online from the broker" wait_for 30 online "$id"
sleep 3
kill -0 "${pids[0]}" 2> /dev/null
soak_check "the vacuum's camera over WebRTC on the home network (H.264, Opus as G.711)" "$id"
# Once the viewer is gone (Chrome's WebRTC times out in ~35 s), the
# engine's 5 s and the session's 10 s: the camera stopped.
wait_for 120 sh -c "sed 's/\x1b\[[0-9;]*m//g' '$PRIV/hub.log' | grep -q \"the vacuum's camera stopped\""
kill -INT "${pids[0]}" 2> /dev/null
sleep 1
say "the fake: $(tail -1 "$PRIV/fake.log")"
checks=$(log | grep -c 'refused its camera.s pattern')
check "the wrong pattern reached the vacuum once ($checks)" test "$checks" = 1
methods=$(sed -n 's/.*methods \[\(.*\)\]$/\1/p' "$PRIV/fake.log")
check "only the camera's commands, never a move or Roborock's relay ($methods)" \
  sh -c "! printf '%s' '$methods' | tr ',' '\n' | tr -d ' \"' | grep -v -x -E 'get_homesec_connect_status|check_homesec_password|start_camera_preview|stop_camera_preview|send_sdp_to_robot|get_device_sdp|send_ice_to_robot|get_device_ice|start_voice_chat|switch_video_quality'"
check "the camera was stopped after (stop_camera_preview)" sh -c "grep -q 'stops [1-9]' '$PRIV/fake.log'"
cands=$(sed -n 's/^hub candidates \[\(.*\)\]$/\1/p' "$PRIV/fake.log")
say "the hub's candidates to the vacuum: ${cands:-none}"
# Host candidates on loopback or private addresses only: no STUN or TURN.
check "only home-network candidates, never STUN's or a relay's" \
  sh -c "test -n '$cands' && ! printf '%s' '$cands' | tr ',' '\n' | tr -d ' \"' | grep -v -E '^(127\.|10\.|192\.168\.|172\.(1[6-9]|2[0-9]|3[01])\.)[0-9.]+host$'"
rec=$(sqlite3 "$PRIV/hub/hub.db" "select password from cameras limit 1" 2> /dev/null)
check "the camera's password is the kept login (rr1.), not the pattern" sh -c "printf '%s' '$rec' | grep -q '^rr1\\.'"
no_leaks "Roborock" rr-fake-token-0001 LocalKeyS7aaaaaa fakeS1secret fakeH1hmac fakeK1salt "$(printf 1235 | md5sum | cut -d' ' -f1)"
say "events: none (the vacuum's camera has none; the broker's connection is its presence)"
say ""
say "Roborock QA: $fails failed"
exit $((fails > 0))
