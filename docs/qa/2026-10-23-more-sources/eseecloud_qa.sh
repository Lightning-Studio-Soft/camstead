#!/usr/bin/env bash
# ESeeCloud's newer stream (ADR 0090), end to end on this machine, from
# the repo root:
#   nix develop .#rust -c docs/qa/2026-10-23-more-sources/eseecloud_qa.sh <out>
#
# No device: camstead-bubble's fake as a newer ESeeCloud camera
# (`fake_bubble --livestream`: /livestream/11 H.265, /12 H.264, A-law, its
# body in chunks, /snapshot). A fresh hub: a wrong password twice (one
# reaches the camera), the camera added by the eseecloud preset (bubble
# tried first, then the newer stream), online, a 20 s soak with sound in
# headless Chrome, H.265 main at the hub's headless viewer, its picture,
# nothing secret in the log or database. No events: the stream has none.
#
# Ports (ADR's QA range): the camera 20000, hub 20005 (UDP 20006,
# console 20007).
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
QA=$ROOT/docs/qa/2026-10-23-more-sources
PRIV=$QA/private/eseecloud
rm -rf "$PRIV"
mkdir -p "$PRIV" "$OUT"
OUT=$(cd "$OUT" && pwd)
CAM=20000 PORT=20005 UDP=20006 DEV=20007
export CARGO_INCREMENTAL=0 CAMSTEAD_BRAND_SCAN=off
QA_TXT=eseecloud.txt
# shellcheck source=../2026-10-23-bridges/lib.sh
. "$ROOT/docs/qa/2026-10-23-bridges/lib.sh"
say "ESeeCloud's newer stream QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80) (and the working tree)"
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --bin camstead-hub --example live_probe &&
  cargo build -q -p camstead-bubble --features fake --example fake_bubble) || exit 1

PASS="qa-es-$(od -An -N5 -tx1 /dev/urandom | tr -d ' \n')"
"$ROOT/hub/target/debug/examples/fake_bubble" --port "$CAM" --password "$PASS" --inputs 1 --h265 --livestream --chunked > "$PRIV/fake.log" 2>&1 &
pids+=($!)
sleep 2

HUB_LOG=info,str0m=warn,camstead_bubble=debug start_hub
login() { jq -cn --arg h "$1" --arg p "$2" '{preset:"eseecloud", host:$h, username:"admin", password:$p}'; }
for try in 1 2; do
  say "a wrong password, try $try: $(add "$(login "127.0.0.1:$CAM" not-the-password)" | jq -c .error)"
done
sent=$(log | grep -c 'ESeeCloud device refused the login')
check "a wrong password reached the camera once, not twice ($sent)" test "$sent" = 1
cam=$(add "$(login "127.0.0.1:$CAM" "$PASS")")
id=$(jq -r .id <<< "$cam")
say "added: $(jq -c 'if .error then {error} else {name, model, brand, host, streams: [.streams[] | {id, codec, width, height}], audio: .capabilities.audio, snapshot: .capabilities.snapshot} end' <<< "$cam")"
check "added through the newer stream: H.265 main, H.264 sub, sound and a picture" \
  test "$(jq -c '[.model, [.streams[].codec], .capabilities.audio, .capabilities.snapshot]' <<< "$cam")" = '["ESeeCloud camera",["h265","h264"],true,true]'
check "the camera came online" wait_for 30 online "$id"
soak_check "the camera's sub (H.264, A-law)" "$id"
out=$("$ROOT/hub/target/debug/examples/live_probe" "$API" "$owner" "$id" main 10 h265 "$PRIV/probe-main.annexb" 2>&1 | tail -3 | tr '\n' ' ')
say "the camera's main, live_probe for 10 s: $out"
frames=$(sed -n 's/.*received [A-Za-z0-9]*: \([0-9]*\) frames.*/\1/p' <<< "$out")
probed=$(ffprobe -v error -f hevc -show_entries stream=codec_name,width,height -of csv=p=0 "$PRIV/probe-main.annexb" 2> /dev/null | head -1)
say "ffprobe of what came: ${probed:-nothing}"
check "the camera's H.265 main at the hub's headless viewer (${frames:-0} frames, $probed)" sh -c "[ '${frames:-0}' -gt 60 ] && printf '%s' '$probed' | grep -q '^hevc'"
curl -ksS "$API/v1/cameras/$id/snapshot?stream=main" -H "Authorization: Bearer $owner" -o "$PRIV/snapshot.jpg"
check "its picture is a JPEG from /snapshot" sh -c "head -c 2 '$PRIV/snapshot.jpg' | od -An -tx1 | grep -q 'ff d8'"
say "events: none (the newer stream carries none; ONVIF on 8888 where the camera has it)"
no_leaks "ESeeCloud" "$PASS" not-the-password "$(printf 'admin:%s' "$PASS" | base64)"
say ""
say "ESeeCloud's newer stream QA: $fails failed"
exit $((fails > 0))
