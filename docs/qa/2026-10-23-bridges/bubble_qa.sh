#!/usr/bin/env bash
# ESeeCloud and dvr163 devices over their bubble stream (ADR 0081), end to
# end on this machine, from the repo root:
#   nix develop .#rust -c docs/qa/2026-10-23-bridges/bubble_qa.sh <out>
#
# No device: two of camstead-bubble's fakes (`fake_bubble`), a recorder
# with four inputs (its XML padded to 1024 bytes) and a camera with one
# (its XML unpadded, H.265 main, H.264 sub), both with the test pattern
# and an A-law tone. A fresh hub: a wrong password twice (one reaches the
# recorder), the recorder's inputs as channels, two of them and the camera
# added, online, 20 s soaks with sound in headless Chrome, the camera's
# H.265 main at the hub's headless viewer, nothing secret in the log or
# database.
#
# Ports: the recorder 19830, the camera 19831, hub 19835 (UDP 19836,
# console 19837).
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
QA=$ROOT/docs/qa/2026-10-23-bridges
PRIV=$QA/private/bubble
rm -rf "$PRIV"
mkdir -p "$PRIV" "$OUT"
OUT=$(cd "$OUT" && pwd)
NVR=19830 CAM=19831 PORT=19835 UDP=19836 DEV=19837
export CARGO_INCREMENTAL=0 CAMSTEAD_BRAND_SCAN=off
# shellcheck source=lib.sh
. "$QA/lib.sh"
say "Bubble QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80) (and the working tree)"
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --bin camstead-hub --example live_probe &&
  cargo build -q -p camstead-bubble --features fake --example fake_bubble) || exit 1

PASS="qa-bb-$(od -An -N5 -tx1 /dev/urandom | tr -d ' \n')"
"$ROOT/hub/target/debug/examples/fake_bubble" --port "$NVR" --password "$PASS" --inputs 4 > "$PRIV/fake-nvr.log" 2>&1 &
pids+=($!)
"$ROOT/hub/target/debug/examples/fake_bubble" --port "$CAM" --password "$PASS" --inputs 1 --h265 --plain-xml > "$PRIV/fake-cam.log" 2>&1 &
pids+=($!)
sleep 2

HUB_LOG=info,str0m=warn,camstead_bubble=debug start_hub
login() { jq -cn --arg h "$1" --arg p "$2" --argjson extra "$3" '{host:$h, username:"admin", password:$p} + $extra'; }
for try in 1 2; do
  say "a wrong password, try $try: $(add "$(login "127.0.0.1:$NVR" not-the-password '{"preset":"eseecloud"}')" | jq -c .error)"
done
sent=$(log | grep -c 'bubble device refused the login')
check "a wrong password reached the recorder once, not twice ($sent)" test "$sent" = 1
r=$(add "$(login "127.0.0.1:$NVR" "$PASS" '{"preset":"eseecloud"}')")
say "the recorder's inputs: $(jq -c '.error.device | {kind, name, channels: [.channels[] | {channel, name}]}' <<< "$r")"
check "the preset answers choose_channel with its four inputs" test "$(jq -r '.error.code + " " + (.error.device.channels | length | tostring)' <<< "$r")" = "choose_channel 4"
ch2=$(add "$(login "127.0.0.1:$NVR" "$PASS" '{"brand":"bubble","channel":1}')")
ch4=$(add "$(login "127.0.0.1:$NVR" "$PASS" '{"brand":"bubble","channel":3}')")
cam=$(add "$(login "127.0.0.1:$CAM" "$PASS" '{"preset":"eseecloud"}')")
c2=$(jq -r .id <<< "$ch2") c4=$(jq -r .id <<< "$ch4") c1=$(jq -r .id <<< "$cam")
for j in "$ch2" "$ch4" "$cam"; do
  say "added: $(jq -c 'if .error then {error} else {name, brand, host, streams: [.streams[] | {id, codec, width, height}], audio: .capabilities.audio} end' <<< "$j")"
done
check "two inputs added as channels 2 and 4" test "$(jq -r .name <<< "$ch2")/$(jq -r .name <<< "$ch4")" = "Channel 2/Channel 4"
check "the camera added without a channel, H.265 main and H.264 sub" test "$(jq -c '[.streams[].codec]' <<< "$cam")" = '["h265","h264"]'
check "channel 2 came online" wait_for 30 online "$c2"
check "channel 4 came online" wait_for 30 online "$c4"
check "the camera came online" wait_for 30 online "$c1"
soak_check "the recorder's channel 2 (H.264, A-law)" "$c2"
soak_check "the camera's sub (H.264, A-law)" "$c1"
out=$("$ROOT/hub/target/debug/examples/live_probe" "$API" "$owner" "$c1" main 10 h265 "$PRIV/probe-main.annexb" 2>&1 | tail -3 | tr '\n' ' ')
say "the camera's main, live_probe for 10 s: $out"
frames=$(sed -n 's/.*received [A-Za-z0-9]*: \([0-9]*\) frames.*/\1/p' <<< "$out")
probed=$(ffprobe -v error -f hevc -show_entries stream=codec_name,width,height -of csv=p=0 "$PRIV/probe-main.annexb" 2> /dev/null | head -1)
say "ffprobe of what came: ${probed:-nothing}"
check "the camera's H.265 main at the hub's headless viewer (${frames:-0} frames, $probed)" sh -c "[ '${frames:-0}' -gt 60 ] && printf '%s' '$probed' | grep -q '^hevc'"
no_leaks "Bubble" "$PASS" not-the-password
say ""
say "Bubble QA: $fails failed"
exit $((fails > 0))
