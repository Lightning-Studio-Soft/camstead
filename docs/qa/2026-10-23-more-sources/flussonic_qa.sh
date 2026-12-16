#!/usr/bin/env bash
# Flussonic Media Server (ADR 0092), end to end on this machine, from the
# repo root:
#   nix develop .#rust -c docs/qa/2026-10-23-more-sources/flussonic_qa.sh <out>
#
# No server: camstead-flussonic's fake (`fake_flussonic` over HTTPS with
# its own certificate: the API behind Basic auth, its streams two to a
# page, MSE-LD with the test pattern and an AAC tone, previews, episodes).
# A fresh hub: a wrong login twice (one reaches the server), its streams
# as channels, the disabled one refused, two added (H.264 with AAC, and
# H.265), online, a 20 s soak with sound in headless Chrome, the H.265
# stream at the hub's headless viewer, a face as a person and a vehicle,
# a preview, the server's sessions dropped and the hub playing again,
# nothing secret in the log or database.
#
# Ports: the server 20020, hub 20025 (UDP 20026, console 20027).
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
QA=$ROOT/docs/qa/2026-10-23-more-sources
PRIV=$QA/private/flussonic
rm -rf "$PRIV"
mkdir -p "$PRIV" "$OUT"
OUT=$(cd "$OUT" && pwd)
SRV=20020 PORT=20025 UDP=20026 DEV=20027
export CARGO_INCREMENTAL=0 CAMSTEAD_BRAND_SCAN=off
QA_TXT=flussonic.txt
# shellcheck source=../2026-10-23-bridges/lib.sh
. "$ROOT/docs/qa/2026-10-23-bridges/lib.sh"
say "Flussonic QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80) (and the working tree)"
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --bin camstead-hub --example live_probe &&
  cargo build -q -p camstead-flussonic --features fake --example fake_flussonic) || exit 1

PASS="qa-fl-$(od -An -N5 -tx1 /dev/urandom | tr -d ' \n')"
"$ROOT/hub/target/debug/examples/fake_flussonic" --port "$SRV" --password "$PASS" --tls > "$PRIV/fake.log" 2>&1 &
pids+=($!)
sleep 2

HUB_LOG=info,str0m=warn,camstead_flussonic=debug start_hub
login() { jq -cn --arg h "$1" --arg p "$2" --argjson extra "$3" '{host:$h, username:"flussonic", password:$p} + $extra'; }
for try in 1 2; do
  say "a wrong login, try $try: $(add "$(login "127.0.0.1:$SRV" not-the-password '{"preset":"flussonic"}')" | jq -c .error)"
done
refused=$(curl -sk "https://127.0.0.1:$SRV/_fake/state" | jq -r .refused)
check "a wrong login reached Flussonic once, not twice ($refused)" test "$refused" = 1
r=$(add "$(login "127.0.0.1:$SRV" "$PASS" '{"preset":"flussonic"}')")
say "its streams: $(jq -c '.error.device | {kind, name, channels: [.channels[] | {channel, name, online}]}' <<< "$r")"
check "the preset answers choose_channel with its four streams" test "$(jq -r '.error.code + " " + (.error.device.channels | length | tostring)' <<< "$r")" = "choose_channel 4"
off=$(add "$(login "127.0.0.1:$SRV" "$PASS" '{"brand":"flussonic","channel":3}')")
check "the disabled stream is refused" test "$(jq -r .error.code <<< "$off")" != null
door=$(add "$(login "127.0.0.1:$SRV" "$PASS" '{"brand":"flussonic","channel":0}')")
garage=$(add "$(login "127.0.0.1:$SRV" "$PASS" '{"brand":"flussonic","channel":1}')")
for j in "$door" "$garage"; do
  say "added: $(jq -c 'if .error then {error} else {name, brand, host, streams: [.streams[] | {id, codec, width, height}], audio: .capabilities.audio} end' <<< "$j")"
done
d=$(jq -r .id <<< "$door") g=$(jq -r .id <<< "$garage")
check "Front door added (H.264 with sound), Garage (H.265)" \
  test "$(jq -r .name <<< "$door")/$(jq -r '.streams[0].codec' <<< "$door")/$(jq -r '.streams[0].codec' <<< "$garage")" = "Front door/h264/h265"
check "Front door came online" wait_for 30 online "$d"
check "Garage came online" wait_for 30 online "$g"
soak_check "Front door over MSE-LD (H.264, AAC)" "$d"
SOAK_SECS=15 probe_out=$("$ROOT/hub/target/debug/examples/live_probe" "$API" "$owner" "$g" sub 15 h265 "$PRIV/probe-garage.annexb" 2>&1 | tail -3 | tr '\n' ' ')
say "Garage, live_probe for 15 s: $probe_out"
frames=$(sed -n 's/.*received [A-Za-z0-9]*: \([0-9]*\) frames.*/\1/p' <<< "$probe_out")
probed=$(ffprobe -v error -f hevc -show_entries stream=codec_name,width,height -of csv=p=0 "$PRIV/probe-garage.annexb" 2> /dev/null | head -1)
check "Garage's H.265 at the hub's headless viewer (${frames:-0} frames, $probed)" sh -c "[ '${frames:-0}' -gt 90 ] && printf '%s' '$probed' | grep -q '^hevc'"
sleep 3
curl -sk -X POST "https://127.0.0.1:$SRV/_fake/motion/cam1/on?type=face" > /dev/null
check "a face episode is a person on Front door" wait_for 40 has_kind "$d" person
curl -sk -X POST "https://127.0.0.1:$SRV/_fake/motion/cam1/off" > /dev/null
curl -sk -X POST "https://127.0.0.1:$SRV/_fake/motion/cam1/on?type=vehicle" > /dev/null
check "a vehicle episode is a vehicle" wait_for 40 has_kind "$d" vehicle
curl -sk -X POST "https://127.0.0.1:$SRV/_fake/motion/cam1/off" > /dev/null
say "Front door's events: $(kinds "$d")"
curl -ksS "$API/v1/cameras/$d/snapshot?stream=main" -H "Authorization: Bearer $owner" -o "$PRIV/snapshot.jpg"
check "its preview is a JPEG" sh -c "head -c 2 '$PRIV/snapshot.jpg' | od -An -tx1 | grep -q 'ff d8'"
before=$(curl -sk "https://127.0.0.1:$SRV/_fake/state" | jq -r .sessions)
curl -sk -X POST "https://127.0.0.1:$SRV/_fake/drop" > /dev/null
check "after the server dropped its sessions, the hub opened them again" \
  wait_for 40 sh -c "[ \"\$(curl -sk https://127.0.0.1:$SRV/_fake/state | jq -r .sessions)\" -gt $before ]"
check "and Front door is online" wait_for 30 online "$d"
no_leaks "Flussonic" "$PASS" not-the-password "$(printf 'flussonic:%s' "$PASS" | base64)"
say ""
say "Flussonic QA: $fails failed"
exit $((fails > 0))
