#!/usr/bin/env bash
# The Linux desktop app with a separate hub (README here), test patterns only:
#  1. a hub built from source on this machine, its own data folder and
#     ports (PORT, UDP), its helper the dev cloud (CLOUD, default
#     https://api-dev.mycamstead.com); its owner pairs with curl and adds the
#     pattern camera as ONVIF (the brand picked: the typed-port probe is
#     run v1/probe's);
#  2. at home: the desktop app opens a second link, asks to join and the
#     owner approves it as a member; it watches the pattern live
#     (integration_test/desktop_hub_test.dart, headless);
#  3. away from home: with an owner's invite (POST /v1/pairing-codes), the
#     desktop app pairs, then turns its home-network connections off and
#     does everything through the dev cloud's rendezvous and WebRTC: the
#     API, live video, a clip byte for byte, reconnect
#     (integration_test/remote_hub_test.dart).
# From the repository root, in `nix develop .#rust`, after the hub and the
# fake camera are built:
#   docs/qa/2026-12-05-v1-final/linux/separate_hub.sh <out dir> [lan|away|both]
set -uo pipefail
OUT=${1:?out dir}; WHICH=${2:-both}
ROOT=$(git rev-parse --show-toplevel)
HERE=$ROOT/docs/qa/2026-12-05-v1-final/linux
CLIENTS=$ROOT/docs/qa/2026-10-26-desktop-clients/linux
PRIV=$HERE/private/separate
PORT=${PORT:-18431} UDP=${UDP:-18432}
CLOUD=${CLOUD:-https://api-dev.mycamstead.com}
API=https://127.0.0.1:$PORT
HUB=$ROOT/hub/target/debug/camstead-hub
NAME="QA pattern"
export FVM_CACHE_PATH=${FVM_CACHE_PATH:-$HOME/fvm}
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
: > "$OUT/qa.txt"
pids=()
hub_pid=
cleanup() {
  [ -n "$hub_pid" ] && kill "$hub_pid" 2>/dev/null
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
  RTSP=18474 ONVIF=18475 "$HERE/pattern_camera.sh" "$PRIV/pattern" stop
}
trap cleanup EXIT
say() { printf '%s\n' "$*" | sed "s|$ROOT|<repo>|g; s|$HOME|~|g" | tee -a "$OUT/qa.txt"; }
fail() { say "FAIL: $*"; exit 1; }
owner=
as_owner() { curl -ksS -H "Authorization: Bearer $owner" -H 'content-type: application/json' "$@"; }
field() { grep -o "\"$1\":\"[^\"]*\"" | head -1 | cut -d'"' -f4; }

CAM=$(RTSP=18474 ONVIF=18475 "$HERE/pattern_camera.sh" "$PRIV/pattern" start) || fail "the pattern camera didn't start"
RUST_LOG=info,str0m=warn "$HUB" --data-dir "$PRIV/hub" --port "$PORT" --udp-port "$UDP" --cloud-url "$CLOUD" run \
  >> "$PRIV/hub.log" 2>&1 &
hub_pid=$!
for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
link() { "$HUB" --data-dir "$PRIV/hub" --port "$PORT" pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1; }
code=$(link | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(printf '{"code":"%s","deviceName":"Owner (QA)","platform":"android"}' "$code" |
  curl -ksS -X POST "$API/v1/pair" -H 'content-type: application/json' --data-binary @- | field token)
[ -n "$owner" ] || fail "the owner couldn't pair"
hub=$(as_owner "$API/v1/hub")
say "$(date -Is) 1. a separate hub on :$PORT ($(printf '%s' "$hub" | field version)), helper $(printf '%s' "$hub" | field helperUrl), paired by its owner"
camera=$(printf '{"brand":"onvif","host":"%s","username":"camstead","password":"fake-camera-pw","name":"%s"}' "$CAM" "$NAME" |
  as_owner -X POST "$API/v1/cameras" --data-binary @-)
[ -n "$(printf '%s' "$camera" | field id)" ] || fail "adding: $(printf '%s' "$camera" | head -c 300)"
say "   the camera added as ONVIF at $CAM: $(printf '%s' "$camera" | field name), $(printf '%s' "$camera" | field status)"
status=0

if [ "$WHICH" != away ]; then
  PAIR=$(link)
  log=$PRIV/lan.log
  : > "$log"
  (
    tail -n +1 -F "$log" 2>/dev/null | while IFS= read -r line; do
      case "$line" in
        *"CAMSTEAD_STEP waiting"*)
          sleep 3
          as_owner "$API/v1/pair/requests" > "$PRIV/requests.json"
          id=$(grep -o '"id":"[^"]*"' "$PRIV/requests.json" | head -1 | cut -d'"' -f4)
          asker=$(grep -o '"deviceName":"[^"]*","platform":"[^"]*"' "$PRIV/requests.json" | head -1)
          http=$(as_owner -o /dev/null -w '%{http_code}' -X POST "$API/v1/pair/requests/$id/approve" --data '{"role":"member"}')
          say "   the request ($asker) approved as a member: HTTP $http"
          break
          ;;
      esac
    done
  ) < /dev/null &
  pids+=($!)
  say "2. at home: the desktop app asks to join with a second link"
  (cd "$ROOT/app" && SHOT_HOME="$PRIV/home-lan" nix develop "$ROOT#desktop" -c "$CLIENTS/shots.sh" "$OUT/lan" \
    integration_test/desktop_hub_test.dart --dart-define=PAIR_URI="$PAIR" --dart-define=CAMERA="$NAME") > "$log" 2>&1
  s=$?; status=$((status + s))
  say "   app: exit $s, $(grep -E 'All tests passed|Some tests failed' "$log" | tail -1)"
  sed 's/^/   app: /' "$OUT/lan/results.txt" | tee -a "$OUT/qa.txt"
fi

if [ "$WHICH" != lan ]; then
  # A short clip first, for the byte-for-byte download.
  cam_id=$(as_owner "$API/v1/cameras" | grep -o '"id":"[^"]*"' | head -1 | cut -d'"' -f4)
  clip=$(as_owner -X POST "$API/v1/cameras/$cam_id/recording" --data '{"stream":"sub"}' | field id)
  sleep 8
  as_owner -o /dev/null -X DELETE "$API/v1/cameras/$cam_id/recording/$clip"
  sleep 3
  say "3. away: a manual clip on the hub ($clip); an owner's invite for the desktop app"
  invite=$(as_owner -X POST "$API/v1/pairing-codes" --data '{}' | field uri)
  [ -n "$invite" ] || fail "no invite"
  log=$PRIV/away.log
  (cd "$ROOT/app" && SHOT_HOME="$PRIV/home-away" nix develop "$ROOT#desktop" -c "$CLIENTS/shots.sh" "$OUT/away" \
    integration_test/remote_hub_test.dart --dart-define=PAIR_URI="$invite" --dart-define=HUB_HOST=127.0.0.1 \
    --dart-define=RENDEZVOUS_URL="$CLOUD" --dart-define=REQUIRE_VIDEO=true --dart-define=REQUIRE_CLIP=true) > "$log" 2>&1
  s=$?; status=$((status + s))
  say "   app: exit $s, $(grep -E 'All tests passed|Some tests failed' "$log" | tail -1)"
  sed 's/^/   app: /' "$OUT/away/results.txt" | tee -a "$OUT/qa.txt"
  say "   hub log, remote: $(grep -ciE 'rendezvous|remote' "$PRIV/hub.log") lines; last: $(grep -iE 'rendezvous|remote session|peer' "$PRIV/hub.log" | tail -1 | cut -c1-200)"
fi
exit $status
