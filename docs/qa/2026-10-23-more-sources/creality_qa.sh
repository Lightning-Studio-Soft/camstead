#!/usr/bin/env bash
# Creality K2 printers' cameras (ADR 0093), end to end on this machine,
# from the repo root:
#   nix develop .#rust -c docs/qa/2026-10-23-more-sources/creality_qa.sh <out>
#
# No printer: camstead-creality's fake (`fake_creality`: the page, the
# base64 offer and answer with the K2's quirks, the cloudkeys test pattern
# over WebRTC). A fresh hub: something else at another port refused, the
# printer added by the creality preset with no login, online, a 20 s soak
# in headless Chrome, a video-only offer, one session for every viewer,
# no login stored. No sound or events: the printer's camera has none.
#
# Ports: the printer 20030, hub 20035 (UDP 20036, console 20037).
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
QA=$ROOT/docs/qa/2026-10-23-more-sources
PRIV=$QA/private/creality
rm -rf "$PRIV"
mkdir -p "$PRIV" "$OUT"
OUT=$(cd "$OUT" && pwd)
PRN=20030 PORT=20035 UDP=20036 DEV=20037
export CARGO_INCREMENTAL=0 CAMSTEAD_BRAND_SCAN=off
QA_TXT=creality.txt
# shellcheck source=../2026-10-23-bridges/lib.sh
. "$ROOT/docs/qa/2026-10-23-bridges/lib.sh"
say "Creality QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80) (and the working tree)"
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --bin camstead-hub &&
  cargo build -q -p camstead-creality --features fake --example fake_creality) || exit 1

"$ROOT/hub/target/debug/examples/fake_creality" --port "$PRN" > "$PRIV/fake.log" 2>&1 &
pids+=($!)
sleep 2

HUB_LOG=info,str0m=warn,camstead_creality=debug start_hub
preset=$(hub GET /v1/catalog | jq -c '.brands[] | select(.name == "Creality") | .presets[0] | {id, driver, noLogin}')
say "the catalog: $preset"
check "the creality preset asks for no login" test "$preset" = '{"id":"creality","driver":"creality","noLogin":true}'
wrong=$(add "{\"preset\":\"creality\",\"host\":\"127.0.0.1:$DEV\",\"username\":\"\",\"password\":\"\"}")
say "the hub's own console as a printer: $(jq -c .error <<< "$wrong")"
check "a page that isn't a K2's is refused" test "$(jq -r .error.code <<< "$wrong")" != null
cam=$(add "{\"preset\":\"creality\",\"host\":\"127.0.0.1:$PRN\",\"username\":\"\",\"password\":\"\"}")
say "added: $(jq -c 'if .error then {error} else {name, model, brand, host, streams: [.streams[] | {id, codec, width, height}], audio: .capabilities.audio} end' <<< "$cam")"
id=$(jq -r .id <<< "$cam")
check "the printer added (Creality K2, H.264, no sound)" test "$(jq -r '.model + " " + .streams[0].codec + " " + (.capabilities.audio // false | tostring)' <<< "$cam")" = "Creality K2 h264 false"
check "the printer came online" wait_for 30 online "$id"
soak_check "the printer's camera over WebRTC (H.264, no sound)" "$id" 0
kill -INT "${pids[0]}" 2> /dev/null
sleep 1
say "the fake: $(tail -1 "$PRIV/fake.log")"
check "every offer was video only" sh -c "grep -q 'offers with sound 0' '$PRIV/fake.log'"
calls=$(sed -n 's/.*calls \([0-9]*\),.*/\1/p' "$PRIV/fake.log")
check "one session at a time served the hub's stream and the soak (${calls:-?} calls)" test "${calls:-99}" -le 3
sqlite3 "$PRIV/hub/hub.db" "select count(*) from cameras where password != ''" > "$PRIV/passwords.txt" 2> /dev/null
check "no login stored" test "$(cat "$PRIV/passwords.txt")" = 0
say "events: none (the printer's camera has none; its page every 15 s is its presence)"
say ""
say "Creality QA: $fails failed"
exit $((fails > 0))
