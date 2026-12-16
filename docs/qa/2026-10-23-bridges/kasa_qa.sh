#!/usr/bin/env bash
# TP-Link Kasa cameras (ADR 0079), end to end on this machine, from the
# repo root:
#   nix develop .#rust -c docs/qa/2026-10-23-bridges/kasa_qa.sh <out>
#
# No camera: two fake Kasa cameras (`fake_kasa`) on loopback addresses of
# their own, 127.0.0.1 answering in chunks (the KD110's and KC401's way)
# and 127.0.0.2 without (the KC200's), each with its own certificate, the
# test pattern and a µ-law tone, get_sysinfo on its info port; a fresh hub
# with CAMSTEAD_KASA_PORTS (the cameras' fixed ports moved, never the
# host). A wrong TP-Link password twice (one reaches the camera), both
# cameras added with their names, online, 20 s soaks with sound in headless
# Chrome, the camera's one stream held by the hub (another client is
# turned away), nothing secret in the log or database.
#
# Ports: the fakes' stream 19790 and info 19791 (on both addresses), hub
# 19795 (UDP 19796, console 19797).
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
QA=$ROOT/docs/qa/2026-10-23-bridges
PRIV=$QA/private/kasa
rm -rf "$PRIV"
mkdir -p "$PRIV" "$OUT"
OUT=$(cd "$OUT" && pwd)
STREAM=19790 INFO=19791 PORT=19795 UDP=19796 DEV=19797
export CARGO_INCREMENTAL=0 CAMSTEAD_BRAND_SCAN=off CAMSTEAD_KASA_PORTS="stream=$STREAM,info=$INFO"
# shellcheck source=lib.sh
. "$QA/lib.sh"
say "Kasa QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git log -1 --format='%h %s' | head -c 80) (and the working tree)"
(cd "$ROOT/hub" && cargo build -q -p camstead-hub --bin camstead-hub &&
  cargo build -q -p camstead-kasa --features fake --example fake_kasa) || exit 1

PASS="qa-tplink-$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n')"
"$ROOT/hub/target/debug/examples/fake_kasa" --bind 127.0.0.1 --stream-port "$STREAM" --info-port "$INFO" --password "$PASS" \
  > "$PRIV/fake1.log" 2>&1 &
pids+=($!)
"$ROOT/hub/target/debug/examples/fake_kasa" --bind 127.0.0.2 --stream-port "$STREAM" --info-port "$INFO" --password "$PASS" --plain \
  > "$PRIV/fake2.log" 2>&1 &
pids+=($!)
sleep 2
say "the fakes: $(grep -h 'fake Kasa' "$PRIV"/fake*.log | sed 's/(certificate \([0-9a-f]\{12\}\)[0-9a-f]*)/(certificate \1…)/' | tr '\n' ';')"

HUB_LOG=info,str0m=warn,camstead_kasa=debug start_hub
login() { jq -cn --arg h "$1" --arg p "$2" '{preset:"kasa", host:$h, username:"owner@example.com", password:$p}'; }
for try in 1 2; do
  say "a wrong TP-Link password, try $try: $(add "$(login 127.0.0.1 not-the-password)" | jq -c .error)"
done
cam1=$(add "$(login 127.0.0.1 "$PASS")")
cam2=$(add "$(login 127.0.0.2 "$PASS")")
c1=$(jq -r .id <<< "$cam1") c2=$(jq -r .id <<< "$cam2")
for j in "$cam1" "$cam2"; do
  say "added: $(jq -c 'if .error then {error} else {name, brand, model, firmware, host, streams: [.streams[] | {id, codec, width, height}], audio: .capabilities.audio} end' <<< "$j")"
done
sent=$(log | grep -c 'refused the TP-Link login')
check "a wrong password reached the camera once, not twice ($sent)" test "$sent" = 1
check "both added with the kasa driver, named from get_sysinfo" test "$(jq -r '.brand + " " + .name' <<< "$cam1")" = "kasa Nursery"
check "the second (no chunks) added too" test "$(jq -r .brand <<< "$cam2")" = kasa
check "the chunked camera came online" wait_for 30 online "$c1"
check "the plain camera came online" wait_for 30 online "$c2"
soak_check "the chunked camera (H.264, µ-law)" "$c1"
soak_check "the plain camera" "$c2"
# Another client while the hub holds the stream: the camera's one stream is taken.
auth=$(printf '%s' "owner@example.com:$(printf '%s' "$PASS" | base64)" | base64 -w0)
code=$(curl -ks -o /dev/null -w '%{http_code}' --max-time 3 -H "Authorization: Basic $auth" "https://127.0.0.1:$STREAM/https/stream/mixed")
check "another client is turned away while the hub watches (HTTP $code)" test "$code" = 503
no_leaks "Kasa" "$PASS" not-the-password "$(printf '%s' "$PASS" | base64)"
say ""
say "Kasa QA: $fails failed"
exit $((fails > 0))
