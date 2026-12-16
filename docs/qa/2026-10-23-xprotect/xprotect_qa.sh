#!/usr/bin/env bash
# Milestone XProtect (ADR 0098), end to end on this machine, from the repo
# root:
#   nix develop .#rust -c docs/qa/2026-10-23-xprotect/xprotect_qa.sh <out>
#
# No server: camstead-xprotect's fake API Gateway (`fake_xprotect` over
# HTTPS with its own certificate: the identity provider for a basic user
# and a Windows user by NTLM, the configuration API, WebRTC sessions that
# offer the test pattern and a 440 Hz Opus tone, the Events and State
# WebSocket), and a second one playing a server older than 2025 R2 (no
# deviceId sessions: video only). A fresh hub: a wrong password twice (one
# reaches the server), the cameras as channels, the disabled one refused,
# Front door added by the basic user and Driveway by the Windows user,
# online, 20 s soaks in headless Chrome (Front door with sound), HD's
# session ending after its viewer, a person, motion and a vehicle as hub
# events, a live picture, the events WebSocket dropped and resumed, the
# older server's camera video only, nothing secret in the log or database.
#
# Ports: the server 20200, the older one 20201, hub 20205 (UDP 20206,
# console 20207).
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
QA=$ROOT/docs/qa/2026-10-23-xprotect
PRIV=$QA/private
rm -rf "$PRIV"
mkdir -p "$PRIV" "$OUT"
OUT=$(cd "$OUT" && pwd)
SRV=20200 OLD=20201 PORT=20205 UDP=20206 DEV=20207
export CARGO_INCREMENTAL=0 CAMSTEAD_BRAND_SCAN=off
QA_TXT=xprotect.txt
# shellcheck source=../2026-10-23-bridges/lib.sh
. "$ROOT/docs/qa/2026-10-23-bridges/lib.sh"
say "XProtect QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80) (and the working tree)"
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --bin camstead-hub --example live_probe &&
  cargo build -q -p camstead-xprotect --features fake --example fake_xprotect) || exit 1

PASS="qa-xp-$(od -An -N5 -tx1 /dev/urandom | tr -d ' \n')"
WIN_USER='CORP\anna'
WIN_PASS=fake-windows-0002
"$ROOT/hub/target/debug/examples/fake_xprotect" --port "$SRV" --password "$PASS" --tls > "$PRIV/fake.log" 2>&1 &
pids+=($!)
"$ROOT/hub/target/debug/examples/fake_xprotect" --port "$OLD" --password "$PASS" --tls --old > "$PRIV/fake-old.log" 2>&1 &
pids+=($!)
sleep 2
state() { curl -sk "https://127.0.0.1:$1/_fake/state"; }
cam_id() { sed -n "s/^camera $2: \([0-9a-f-]*\) .*/\1/p" "$PRIV/$1"; }
front=$(cam_id fake.log 1)

HUB_LOG=info,str0m=warn,camstead_xprotect=debug start_hub
login() { jq -cn --arg h "$1" --arg u "$2" --arg p "$3" --argjson extra "$4" '{host:$h, username:$u, password:$p} + $extra'; }
preset=$(hub GET /v1/catalog | jq -c '.brands[] | select(.name == "Milestone") | .presets[0] | {id, driver, line, setup}')
say "the catalog: $preset"
check "Milestone's xprotect preset is listed" test "$(jq -r .driver <<< "$preset")" = xprotect
for try in 1 2; do
  say "a wrong password, try $try: $(add "$(login "127.0.0.1:$SRV" camstead-viewer not-the-password '{"preset":"xprotect"}')" | jq -c .error)"
done
refused=$(state "$SRV" | jq -r .refused)
check "a wrong password reached XProtect once, not twice ($refused)" test "$refused" = 1
r=$(add "$(login "127.0.0.1:$SRV" camstead-viewer "$PASS" '{"preset":"xprotect"}')")
say "its cameras: $(jq -c '.error.device | {kind, name, channels: [.channels[] | {channel, name, online}]}' <<< "$r")"
check "the preset answers choose_channel with its three cameras" test "$(jq -r '.error.code + " " + (.error.device.channels | length | tostring)' <<< "$r")" = "choose_channel 3"
off=$(add "$(login "127.0.0.1:$SRV" camstead-viewer "$PASS" '{"brand":"xprotect","channel":0}')")
say "Back yard (disabled): $(jq -c .error <<< "$off")"
check "the disabled camera is refused" test "$(jq -r .error.code <<< "$off")" != null
door=$(add "$(login "127.0.0.1:$SRV" camstead-viewer "$PASS" '{"brand":"xprotect","channel":2}')")
drive=$(add "$(login "127.0.0.1:$SRV" "$WIN_USER" "$WIN_PASS" '{"brand":"xprotect","channel":1}')")
for j in "$door" "$drive"; do
  say "added: $(jq -c 'if .error then {error} else {name, brand, model, host, streams: [.streams[] | {id, codec, width, height}], audio: .capabilities.audio} end' <<< "$j")"
done
d=$(jq -r .id <<< "$door") w=$(jq -r .id <<< "$drive")
check "Front door added by the basic user (H.264 with sound)" \
  test "$(jq -r '.name + "/" + .streams[0].codec + "/" + (.capabilities.audio // false | tostring)' <<< "$door")" = "Front door/h264/true"
check "Driveway added by the Windows user (NTLM; no microphone)" \
  test "$(jq -r '.name + "/" + (.capabilities.audio // false | tostring)' <<< "$drive")/$(state "$SRV" | jq -r '.windowsTokens > 0 and .windowsRefused == 0')" = "Driveway/false/true"
check "Front door came online" wait_for 30 online "$d"
check "Driveway came online" wait_for 30 online "$w"
soak_check "Front door over XProtect's WebRTC (H.264, Opus)" "$d"
soak_check "Driveway (H.264, no sound)" "$w" 0
warm=$(state "$SRV" | jq -r .sessionsNow)
probe_out=$("$ROOT/hub/target/debug/examples/live_probe" "$API" "$owner" "$d" main 8 h264 "$PRIV/probe-main.annexb" 2>&1 | tail -3 | tr '\n' ' ')
say "Front door's HD, live_probe for 8 s: $probe_out"
frames=$(sed -n 's/.*received [A-Za-z0-9]*: \([0-9]*\) frames.*/\1/p' <<< "$probe_out")
check "HD plays at the hub's headless viewer (${frames:-0} frames)" test "${frames:-0}" -gt 50
# Main stops 60 s after its last viewer (IDLE_STOP_AFTER), the shared
# session lingers 10 s, then the gateway ends it with its media.
check "HD's XProtect session ended after its viewer (back to the $warm warm ones)" \
  wait_for 150 sh -c "[ \"\$(curl -sk https://127.0.0.1:$SRV/_fake/state | jq -r .sessionsNow)\" -le $warm ]"
sleep 2
ev() { curl -sk -X POST "https://127.0.0.1:$SRV/_fake/event" -H 'content-type: application/json' -d "{\"camera\":\"$front\",\"type\":\"$1\"}"; }
ev 0192a8f0-0000-7000-8000-0000000e0001
check "a person detection is a person on Front door" wait_for 30 has_kind "$d" person
ev 0192a8f0-0000-7000-8000-0000000e0002
ev 6eb95dd6-7ccc-4bce-99f8-af0d0b582d77
check "XProtect's Motion Started is motion" wait_for 30 has_kind "$d" motion
ev 6f55a7a7-d21c-4629-ac18-af1975e395a2
ev 0192a8f0-0000-7000-8000-0000000e0003
check "a vehicle detected is a vehicle" wait_for 30 has_kind "$d" vehicle
say "Front door's events: $(kinds "$d")"
curl -ksS "$API/v1/cameras/$d/snapshot?stream=main" -H "Authorization: Bearer $owner" -o "$PRIV/snapshot.jpg"
check "its live picture is a JPEG" sh -c "head -c 2 '$PRIV/snapshot.jpg' | od -An -tx1 | grep -q 'ff d8'"
before=$(state "$SRV" | jq -r .wsConnections)
curl -sk -X POST "https://127.0.0.1:$SRV/_fake/drop" > /dev/null
sleep 1
ev 6eb95dd6-7ccc-4bce-99f8-af0d0b582d77
check "the events WebSocket came back and resumed its session" \
  wait_for 90 sh -c "s=\$(curl -sk https://127.0.0.1:$SRV/_fake/state); [ \"\$(jq -r .wsConnections <<< \"\$s\")\" -gt $before ] && [ \"\$(jq -r .resumed <<< \"\$s\")\" -ge 1 ]"
check "and Front door is online" wait_for 30 online "$d"
old=$(add "$(login "127.0.0.1:$OLD" camstead-viewer "$PASS" '{"brand":"xprotect","channel":2}')")
say "the older server's Front door: $(jq -c 'if .error then {error} else {name, streams: [.streams[] | {id, codec}], audio: .capabilities.audio} end' <<< "$old")"
o=$(jq -r .id <<< "$old")
check "an older server's camera is added by cameraId, video only" \
  test "$(jq -r '.capabilities.audio // false | tostring' <<< "$old")/$(state "$OLD" | jq -r '.deviceRefused > 0 and .cameraSessions > 0')" = "false/true"
check "and plays" wait_for 30 online "$o"
SOAK_SECS=10 soak_check "the older server's Front door (video only)" "$o" 0
say "the fake's counts: $(state "$SRV" | jq -c '{tokens, refused, windowsTokens, windowsRefused, sessionsStarted, sessionsNow, answers, candidatesIn, candidateReads, frames, sound, wsConnections, subscriptions, resumed, eventsSent, snapshots}')"
no_leaks "XProtect" "$PASS" not-the-password "$WIN_PASS" fake-token- TlRMTVNT
say ""
say "XProtect QA: $fails failed"
exit $((fails > 0))
