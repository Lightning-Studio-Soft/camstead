#!/usr/bin/env bash
# GoPro (ADR 0091), end to end on this machine, from the repo root:
#   nix develop .#rust -c docs/qa/2026-10-23-more-sources/gopro_qa.sh <out>
#
# No camera: two of camstead-gopro's fakes (`fake_gopro`), a HERO12 whose
# webcam streams MPEG-TS over UDP, and an older one over Wi-Fi with no
# webcam (501), so its preview plays (H.265, as HERO13's). A fresh hub
# (`CAMSTEAD_GOPRO_UDP_PORT`): both added by the gopro preset with no
# login, online from their status, nothing streamed while nobody watches,
# 20 s soaks in headless Chrome (H.264; the preview's H.265 at the hub's
# headless viewer), the stream stopped once nobody watches, only the
# Open GoPro calls the driver names, no login stored. No sound or events:
# GoPro sends none.
#
# Ports: the HERO12 20010, the older camera 20011, the stream 20012, hub
# 20015 (UDP 20016, console 20017).
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
QA=$ROOT/docs/qa/2026-10-23-more-sources
PRIV=$QA/private/gopro
rm -rf "$PRIV"
mkdir -p "$PRIV" "$OUT"
OUT=$(cd "$OUT" && pwd)
NEW=20010 OLD=20011 PORT=20015 UDP=20016 DEV=20017
export CARGO_INCREMENTAL=0 CAMSTEAD_BRAND_SCAN=off CAMSTEAD_GOPRO_UDP_PORT=20012
QA_TXT=gopro.txt
# shellcheck source=../2026-10-23-bridges/lib.sh
. "$ROOT/docs/qa/2026-10-23-bridges/lib.sh"
say "GoPro QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80) (and the working tree)"
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --bin camstead-hub --example live_probe &&
  cargo build -q -p camstead-gopro --features fake --example fake_gopro) || exit 1

"$ROOT/hub/target/debug/examples/fake_gopro" --port "$NEW" > "$PRIV/fake-new.log" 2>&1 &
pids+=($!)
"$ROOT/hub/target/debug/examples/fake_gopro" --port "$OLD" --old --no-webcam --hevc-preview > "$PRIV/fake-old.log" 2>&1 &
pids+=($!)
sleep 2

HUB_LOG=info,str0m=warn,camstead_gopro=debug start_hub
preset=$(hub GET /v1/catalog | jq -c '.brands[] | select(.name == "GoPro") | .presets[0] | {id, driver, noLogin}')
say "the catalog: $preset"
check "the gopro preset asks for no login" test "$preset" = '{"id":"gopro","driver":"gopro","noLogin":true}'
new=$(add "{\"preset\":\"gopro\",\"host\":\"127.0.0.1:$NEW\",\"username\":\"\",\"password\":\"\"}")
old=$(add "{\"preset\":\"gopro\",\"host\":\"127.0.0.1:$OLD\",\"username\":\"\",\"password\":\"\"}")
for j in "$new" "$old"; do
  say "added: $(jq -c 'if .error then {error} else {name, model, brand, host, streams: [.streams[] | {id, codec, width, height}], audio: .capabilities.audio} end' <<< "$j")"
done
n=$(jq -r .id <<< "$new") o=$(jq -r .id <<< "$old")
check "the HERO12 added with its webcam (H.264)" test "$(jq -r '.model + " " + .streams[0].codec' <<< "$new")" = "HERO12 Black h264"
check "the older camera added with its preview (H.265)" test "$(jq -r '.model + " " + .streams[0].codec' <<< "$old")" = "GoPro h265"
check "the HERO12 came online from its status" wait_for 30 online "$n"
check "the older camera came online" wait_for 30 online "$o"
sleep 3
streaming=$(curl -s "http://127.0.0.1:$NEW/gopro/webcam/status" | jq -r .status)
check "nothing streams while nobody watches (webcam status $streaming)" test "$streaming" = 1
soak_check "the HERO12's webcam (H.264, no sound)" "$n" 0
probe_out=$("$ROOT/hub/target/debug/examples/live_probe" "$API" "$owner" "$o" sub 15 h265 "$PRIV/probe-old.annexb" 2>&1 | tail -3 | tr '\n' ' ')
say "the older camera's preview, live_probe for 15 s: $probe_out"
frames=$(sed -n 's/.*received [A-Za-z0-9]*: \([0-9]*\) frames.*/\1/p' <<< "$probe_out")
probed=$(ffprobe -v error -f hevc -show_entries stream=codec_name,width,height -of csv=p=0 "$PRIV/probe-old.annexb" 2> /dev/null | head -1)
say "ffprobe of what came: ${probed:-nothing}"
check "the preview's H.265 at the hub's headless viewer (${frames:-0} frames, $probed)" sh -c "[ '${frames:-0}' -gt 90 ] && printf '%s' '$probed' | grep -q '^hevc'"
check "the HERO12's webcam stopped once nobody watched" wait_for 90 sh -c "[ \"\$(curl -s http://127.0.0.1:$NEW/gopro/webcam/status | jq -r .status)\" = 1 ]"
kill -INT "${pids[0]}" "${pids[1]}" 2> /dev/null
sleep 1
for f in new old; do
  say "the $f fake: $(tail -1 "$PRIV/fake-$f.log")"
done
check "only the Open GoPro calls the driver names (never the shutter or a setting)" \
  sh -c "! grep -h 'paths' '$PRIV'/fake-*.log | grep -o '\"[^\"]*\"' | grep -v -E '\"/gopro/(webcam/(status|start|stop|exit)|camera/(stream/(start|stop)|keep_alive|info)|version)\"'"
check "kept alive while it streamed" sh -c "grep -q 'keep-alives [1-9]' '$PRIV/fake-new.log'"
sqlite3 "$PRIV/hub/hub.db" "select count(*) from cameras where password != ''" > "$PRIV/passwords.txt" 2> /dev/null
check "no login stored for either camera" test "$(cat "$PRIV/passwords.txt")" = 0
say "events: none (GoPro has none; its status every 15 s is its presence)"
say ""
say "GoPro QA: $fails failed"
exit $((fails > 0))
