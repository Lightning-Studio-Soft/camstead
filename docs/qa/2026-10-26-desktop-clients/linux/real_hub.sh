#!/usr/bin/env bash
# The Linux desktop app against a real hub on this machine (ADR 0109;
# README in the folder above). A fresh hub on its own ports (no cloud),
# paired by its owner with curl; the fake ONVIF camera in front of a test
# pattern (mediamtx + ffmpeg); a second `camstead-hub pair` link for the
# app, which asks to join (ADR 0107) and waits; the owner approves it as a
# member with curl; the app watches the pattern live
# (integration_test/desktop_hub_test.dart, headless). No real camera.
# From the repository root, in `nix develop .#rust`:
#   docs/qa/2026-10-26-desktop-clients/linux/real_hub.sh <out dir>
# PORT, UDP, DEV_PORT, RTSP and ONVIF move it when another QA runs.
set -uo pipefail
OUT=${1:?out dir}
ROOT=$(git rev-parse --show-toplevel)
HERE=$ROOT/docs/qa/2026-10-26-desktop-clients/linux
PRIV=$HERE/private
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=${PORT:-18631} UDP=${UDP:-18731} DEV=${DEV_PORT:-8233} RTSP=${RTSP:-8664} ONVIF=${ONVIF:-18135}
API=https://127.0.0.1:$PORT
HUB=$ROOT/hub/target/debug/camstead-hub
FAKE=$ROOT/hub/target/debug/examples/fake_onvif_camera
NAME="QA pattern"
pids=()
hub_pid=
cleanup() {
  [ -n "$hub_pid" ] && kill "$hub_pid" 2>/dev/null
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
}
trap cleanup EXIT
: > "$OUT/qa.txt"
say() { printf '%s\n' "$*" | tee -a "$OUT/qa.txt"; }
fail() { say "FAIL: $*"; exit 1; }
owner=
as_owner() { curl -ksS -H "Authorization: Bearer $owner" -H 'content-type: application/json' "$@"; }
field() { grep -o "\"$1\":\"[^\"]*\"" | head -1 | cut -d'"' -f4; }

(cd "$ROOT/hub" && CARGO_INCREMENTAL=0 cargo build -q -p camstead-hub &&
  CARGO_INCREMENTAL=0 cargo build -q -p camstead-onvif --example fake_onvif_camera) || exit 1

# The test pattern (H.264, main 1280x720 and sub 640x360).
printf 'logLevel: warn\nrtspAddress: 127.0.0.1:%s\nrtpAddress: :18998\nrtcpAddress: :18999\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\npaths:\n  all_others:\n' "$RTSP" > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
for s in main:1280x720 sub:640x360; do
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=${s#*:}:rate=10" -c:v libx264 -preset ultrafast \
    -tune zerolatency -g 10 -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$RTSP/${s%%:*}" > "$PRIV/ffmpeg-${s%%:*}.log" 2>&1 &
  pids+=($!)
done
"$FAKE" "127.0.0.1:$ONVIF" --rtsp "rtsp://127.0.0.1:$RTSP" > "$PRIV/fake.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 40); do grep -q listening "$PRIV/fake.log" && break; sleep 0.25; done
say "a test pattern behind the fake ONVIF camera at 127.0.0.1:$ONVIF"

RUST_LOG=info,str0m=warn "$HUB" --data-dir "$PRIV/hub" --port "$PORT" --udp-port "$UDP" \
  --no-cloud --dev-http "127.0.0.1:$DEV" run >> "$PRIV/hub.log" 2>&1 &
hub_pid=$!
for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
link() { "$HUB" --data-dir "$PRIV/hub" --port "$PORT" --no-cloud pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1; }
code=$(link | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(printf '{"code":"%s","deviceName":"Owner (QA)","platform":"android"}' "$code" |
  curl -ksS -X POST "$API/v1/pair" -H 'content-type: application/json' --data-binary @- | field token)
[ -n "$owner" ] || fail "the owner couldn't pair"
say "1. a fresh hub (no cloud) on :$PORT, paired by its owner"
camera=$(printf '{"brand":"onvif","host":"127.0.0.1:%s","username":"camstead","password":"fake-camera-pw","name":"%s"}' "$ONVIF" "$NAME" |
  as_owner -X POST "$API/v1/cameras" --data-binary @-)
[ -n "$(printf '%s' "$camera" | field id)" ] || fail "adding: $(printf '%s' "$camera" | head -c 300)"
say "2. the camera added: $(printf '%s' "$camera" | field name), $(printf '%s' "$camera" | field status)"

PAIR=$(link)
[ -n "$PAIR" ] || fail "no second link"
say "3. a second link for the app (camstead-hub pair)"

log=$PRIV/journey.log
: > "$log"
# The owner answers once the app says it waits.
(
  tail -n +1 -F "$log" 2>/dev/null | while IFS= read -r line; do
    case "$line" in
      *"CAMSTEAD_STEP waiting"*)
        sleep 3
        as_owner "$API/v1/pair/requests" > "$PRIV/requests.json"
        id=$(grep -o '"id":"[^"]*"' "$PRIV/requests.json" | head -1 | cut -d'"' -f4)
        asker=$(grep -o '"deviceName":"[^"]*","platform":"[^"]*"' "$PRIV/requests.json" | head -1)
        http=$(as_owner -o "$PRIV/approved.json" -w '%{http_code}' -X POST "$API/v1/pair/requests/$id/approve" \
          --data '{"role":"member"}')
        say "4. the request ($asker) approved as a member: HTTP $http"
        break
        ;;
    esac
  done
) < /dev/null &
answerer=$!
pids+=($answerer)

(cd "$ROOT/app" && rm -rf build/qa-hub-home &&
  SHOT_HOME=build/qa-hub-home nix develop ..#desktop -c "$HERE/shots.sh" "$OUT" \
    integration_test/desktop_hub_test.dart --dart-define=PAIR_URI="$PAIR" --dart-define=CAMERA="$NAME") \
  > "$log" 2>&1
status=$?
grep -E "All tests passed|Some tests failed|\[E\]" "$log" | tail -3 | tee -a "$OUT/qa.txt"
sed 's/^/   app: /' "$OUT/results.txt" | tee -a "$OUT/qa.txt"
devices=$(as_owner "$API/v1/devices")
say "5. the hub's devices: $(printf '%s' "$devices" | grep -o '"name":"[^"]*","platform":"[^"]*","role":"[^"]*"' | tr '\n' ' ')"
exit $status
