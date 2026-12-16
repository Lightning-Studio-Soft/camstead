#!/usr/bin/env bash
# Cameras whose keys come from the maker's cloud (ADR 0060), end to end
# against fakes: the fake Xiaomi cloud and miss camera (camstead-xiaomi's
# `fake_xiaomi`), the fake eufy cloud and station (camstead-eufy's
# `fake_eufy`), and a fresh hub built with the `qa` feature (its drivers
# take the fakes' addresses from the environment; release builds can't).
# Made-up accounts, ids and keys; test patterns and tones. No camera, no
# device, no maker's real server.
#   1. the catalog names the maker;
#   2. without the opt-in: refused, and the fake cloud saw no request;
#   3. a code check (`maker_code_needed`, a wrong code, the right one);
#   4. a refused password, sent once for two tries;
#   5. added with the opt-in: online from its video, live view on sub and
#      main at a headless WebRTC viewer (the hub's `live_probe`, str0m:
#      H.265, which headless Chrome can't decode), frames, sound, ffprobe;
#   6. the maker's cloud down: adding fails fast; a hub restarted while
#      it's down shows the camera offline within the hub's usual time, and
#      online again once the cloud is back;
#   7. eufy, the same steps (when the eufy fake is built);
#   8. no password, email or token in the hub's log.
# From the repo root:
#   nix develop .#rust -c docs/qa/2026-10-21-cloud-keys/cloud_keys_qa.sh <out>
set -uo pipefail
OUT=${1:?the output folder}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
PRIV=$ROOT/docs/qa/2026-10-21-cloud-keys/private/run
PORT=19643 UDP=19653 DEV=19683
XCLOUD=127.0.0.1:18700 XCAM=127.0.0.2:18708
ECLOUD=127.0.0.1:18720 ESTATION=127.0.0.3 EP2P=18728
PASSWORD=fake-mi-password-1
mkdir -p "$OUT" "$PRIV"
rm -rf "$PRIV/hub"
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
fails=0
check() { if [ "$1" = 0 ]; then say "ok: $2"; else say "FAILED: $2"; fails=$((fails + 1)); fi; }

say "building the hub (qa feature) and the fakes"
(cd "$ROOT/hub" && CARGO_INCREMENTAL=0 cargo build -q -p camstead-hub --features qa &&
  CARGO_INCREMENTAL=0 cargo build -q -p camstead-hub --features qa --example live_probe &&
  CARGO_INCREMENTAL=0 cargo build -q -p camstead-xiaomi --features fake --example fake_xiaomi) || exit 1
EUFY=0
if (cd "$ROOT/hub" && CARGO_INCREMENTAL=0 cargo build -q -p camstead-eufy --features fake --example fake_eufy 2> /dev/null); then
  EUFY=1
fi
BIN=$ROOT/hub/target/debug

XIAOMI_QA_PASSWORD=$PASSWORD "$BIN/examples/fake_xiaomi" "$XCLOUD" "$XCAM" h265 opus udp > "$PRIV/fake_xiaomi.log" 2>&1 &
pids+=($!)
if [ "$EUFY" = 1 ]; then
  "$BIN/examples/fake_eufy" --http "${ECLOUD##*:}" --ip "$ESTATION" --p2p "$EP2P" --codec h265 > "$PRIV/fake_eufy.log" 2>&1 &
  pids+=($!)
fi
sleep 1

hub_pid=
run_hub() { # a hub on PRIV/hub (fresh the first time), the fakes as the makers' servers
  CAMSTEAD_QA_XIAOMI_CLOUD=http://$XCLOUD CAMSTEAD_QA_XIAOMI_CS2_PORT=${XCAM##*:} \
    CAMSTEAD_QA_EUFY_CLOUD=http://$ECLOUD CAMSTEAD_QA_EUFY_P2P_PORT=$EP2P \
    RUST_LOG=info,str0m=warn "$BIN/camstead-hub" \
    --data-dir "$PRIV/hub" --no-cloud --port "$PORT" --udp-port "$UDP" --dev-http "127.0.0.1:$DEV" run \
    >> "$PRIV/hub.log" 2>&1 &
  hub_pid=$!
  pids+=($hub_pid)
  for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && return; sleep 0.5; done
  fail "the hub didn't start"
}
: > "$PRIV/hub.log"
run_hub
link=$("$BIN/camstead-hub" --data-dir "$PRIV/hub" --port "$PORT" pair 2> /dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(hub POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | jq -r .token)
[ -n "$owner" ] && [ "$owner" != null ] || fail "the owner couldn't pair"
say "the hub: $(cd "$ROOT" && git log -1 --format='%h') with the qa feature; fakes: xiaomi $XCLOUD / $XCAM$([ "$EUFY" = 1 ] && echo ", eufy $ECLOUD / $ESTATION:$EP2P")"

add() { # json body (built with jq: the password never on a command line)
  curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-
}
counts() { curl -sS "http://$XCLOUD/_qa/counts"; }
outage() { curl -sS -X POST "http://$1/_qa/outage?mode=$2" > /dev/null; }
status_of() { hub GET "/v1/cameras/$1" | jq -r .status; }
play() { # label stream seconds: a headless WebRTC viewer offering H.264 and H.265 with Opus
  local label=$1 stream=$2 secs=$3 f out frames opus
  f=$PRIV/live_${label}_$stream.annexb
  out=$("$BIN/examples/live_probe" "$API" "$owner" "$cam" "$stream" "$secs" both "$f" 2>&1 | tr '\n' ' ')
  say "$label $stream: $out"
  frames=$(sed -n 's/.*received [a-zA-Z0-9]*: \([0-9]*\) frames.*/\1/p' <<< "$out")
  opus=$(sed -n 's/.*sound: \([0-9]*\) Opus frames.*/\1/p' <<< "$out")
  if [ -s "$f" ]; then
    say "  ffprobe of what arrived: $(ffprobe -v error -count_frames -select_streams v:0 \
      -show_entries stream=codec_name,width,height,nb_read_frames -of default=nw=1:nk=1 "$f" | tr '\n' ' ')"
  fi
  [ "${frames:-0}" -gt $((secs * 7)) ] && [ "${opus:-0}" -gt $((secs * 35)) ]
  check $? "$label: live view on $stream plays, with sound"
}
live() { # label
  local stream
  for stream in sub main; do play "$1" "$stream" "${LIVE_SECS:-15}"; done
}
wait_status() { # camera status seconds: prints how long it took (ms), or nothing
  local start
  start=$(ms)
  for _ in $(seq 1 $(($3 * 2))); do
    if [ "$(status_of "$1")" = "$2" ]; then echo $(($(ms) - start)); return; fi
    sleep 0.5
  done
}

xbody() { # user extra-json
  jq -cn --arg u "$1" --arg p "$PASSWORD" --argjson x "$2" \
    '{preset:"xiaomi",host:"127.0.0.2",username:$u,password:$p,name:"QA Xiaomi"} + $x'
}

say ""
say "### 1. the catalog"
x=$(hub GET /v1/catalog | jq -c '[.brands[].presets[] | select(.makerCloud != null) | {id, driver, makerCloud, setup}]')
say "presets with a maker's cloud: $x"
[ "$(jq 'map(.id) | sort == ["eufy-p2p","xiaomi"]' <<< "$x")" = true ]
check $? "the catalog names Xiaomi and eufy as makers' clouds, no other preset"

say ""
say "### 2. without the opt-in"
before=$(counts | jq .requests)
for extra in '{}' '{"makerCloud":false}'; do
  r=$(xbody qa-xiaomi@example.com "$extra" | add)
  say "makerCloud $(jq -c .makerCloud <<< "$extra"): $(jq -c .error.code <<< "$r")"
  [ "$(jq -r .error.code <<< "$r")" = maker_cloud_off ]
  check $? "refused without the opt-in ($extra)"
done
after=$(counts | jq .requests)
say "requests the fake Xiaomi cloud got: $before before, $after after"
[ "$before" = "$after" ]
check $? "nothing was sent to Xiaomi"

say ""
say "### 3. a code check"
r=$(xbody qa-code@example.com '{"makerCloud":true}' | add)
say "first try: $(jq -c '{code: .error.code, sentTo: .error.details.sentTo}' <<< "$r")"
[ "$(jq -r .error.code <<< "$r")" = maker_code_needed ]
check $? "the login asks for the code it sent"
r=$(xbody qa-code@example.com '{"makerCloud":true,"makerCode":"000000"}' | add)
say "a wrong code: $(jq -c .error.code <<< "$r")"
[ "$(jq -r .error.code <<< "$r")" = maker_code_needed ]
check $? "a wrong code asks again"
start=$(ms)
r=$(xbody qa-code@example.com '{"makerCloud":true,"makerCode":"482913"}' | add)
cam=$(jq -r .id <<< "$r")
say "the right code: added in $(($(ms) - start)) ms as $(jq -c '{brand, model, streams: [.streams[] | {id, codec, width, height}]}' <<< "$r")"
[ -n "$cam" ] && [ "$cam" != null ]
check $? "the right code adds the camera"
t=$(wait_status "$cam" online 30)
say "online after ${t:-never} ms"
[ -n "$t" ]
check $? "the camera goes online"
hub DELETE "/v1/cameras/$cam" > /dev/null

say ""
say "### 4. a refused password"
logins=$(counts | jq .passwordLogins)
for _ in 1 2; do
  r=$(jq -cn --arg p wrong-password-9 '{preset:"xiaomi",host:"127.0.0.2",username:"qa-xiaomi@example.com",password:$p,makerCloud:true}' | add)
  say "wrong password: $(jq -c .error.code <<< "$r")"
done
sent=$(($(counts | jq .passwordLogins) - logins))
say "logins sent to Xiaomi for two tries: $sent"
[ "$sent" = 1 ] && [ "$(jq -r .error.code <<< "$r")" = camera_auth_failed ]
check $? "a refused login is sent once, then held"

say ""
say "### 5. added with the opt-in, and played"
start=$(ms)
r=$(xbody qa-xiaomi@example.com '{"makerCloud":true}' | add)
cam=$(jq -r .id <<< "$r")
[ -n "$cam" ] && [ "$cam" != null ] || fail "the camera wasn't added: $r"
say "added in $(($(ms) - start)) ms"
t=$(wait_status "$cam" online 30)
c=$(hub GET "/v1/cameras/$cam")
say "online after ${t:-never} ms: $(jq -c '{brand, model, status, audio: .capabilities.audio, snapshot: .capabilities.snapshot, streams: [.streams[] | {id, codec, width, height, fps}]}' <<< "$c")"
[ "$(jq -r .status <<< "$c")" = online ] && [ "$(jq -r .capabilities.audio <<< "$c")" = true ]
check $? "online from its video, with sound"
keys=$(counts | jq .keys)
live Xiaomi
say "keys Xiaomi handed out so far: $(counts | jq .keys) (was $keys before live view: one per connection)"

say ""
say "### 6. Xiaomi's servers down"
# Live view on main just ended: the hub goes back to sub (one stream at a
# time), which is a new connection, with a new key. Once it streams, the
# cloud goes down; the stream already connected keeps going, and a viewer
# joining it gets its frames.
sleep 8
outage "$XCLOUD" error
sleep 20
say "20 s after Xiaomi's servers went down: $(status_of "$cam")"
[ "$(status_of "$cam")" = online ]
check $? "a camera already streaming keeps streaming"
play Xiaomi-cloud-down sub 5
start=$(ms)
r=$(jq -cn --arg p "$PASSWORD" '{preset:"xiaomi",host:"127.0.0.9",username:"qa-other@example.com",password:$p,makerCloud:true}' | add)
took=$(($(ms) - start))
say "adding while it's down: $(jq -c .error.code <<< "$r") in $took ms"
[ "$(jq -r .error.code <<< "$r")" = maker_cloud_down ] && [ "$took" -lt 20000 ]
check $? "adding answers maker_cloud_down within 20 s"
say "restarting the hub while the cloud is down"
kill "$hub_pid"; wait "$hub_pid" 2> /dev/null
run_hub
t=$(wait_status "$cam" offline 60)
say "after the restart: offline in ${t:-never} ms ($(sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -c "servers didn't answer") tries the maker's servers failed, logged)"
[ -n "$t" ] && [ "$t" -lt 40000 ]
check $? "the camera shows offline, not an endless connecting"
outage "$XCLOUD" off
t=$(wait_status "$cam" online 60)
say "the cloud back: online in ${t:-never} ms"
[ -n "$t" ]
check $? "the camera comes back by itself"
hub DELETE "/v1/cameras/$cam" > /dev/null

if [ "$EUFY" = 1 ]; then
  say ""
  say "### 7. eufy"
  # shellcheck source=/dev/null
  . "$ROOT/docs/qa/2026-10-21-cloud-keys/eufy_part.sh"
else
  say ""
  say "### 7. eufy: skipped (camstead-eufy has no fake_eufy example yet)"
fi

say ""
say "### 8. secrets"
log=$(sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log")
leaks=0
for s in "$PASSWORD" fake-eufy-password-1 wrong-password-9 qa-xiaomi@example.com qa-code@example.com qa.owner@example.com 482913 serviceToken passToken; do
  n=$(grep -c -F -- "$s" <<< "$log")
  [ "$n" = 0 ] || { say "found in the hub's log: one of the secrets ($n lines)"; leaks=$((leaks + 1)); }
done
[ "$leaks" = 0 ]
check $? "no password, account, code or token in the hub's log ($(wc -l <<< "$log") lines)"

say ""
say "failures: $fails"
exit "$fails"
