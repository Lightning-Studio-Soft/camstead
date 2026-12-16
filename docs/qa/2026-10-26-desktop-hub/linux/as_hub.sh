#!/usr/bin/env bash
# The Linux desktop app as the hub (ADR 0109; README in the folder above),
# headless here, no real camera:
#  1. a test pattern (mediamtx + ffmpeg) behind the fake ONVIF camera;
#  2. app A (its own X server, D-Bus session, keyring and home, a
#     StatusNotifierWatcher standing in for the desktop's tray): Welcome →
#     This computer, so the hub runs inside it on 8443; it adds the camera
#     and writes Pair a phone's link (integration_test/desktop_as_hub_test.dart);
#  3. app B (a copy of app/ with its own session and home) opens that link,
#     asks to join and waits (integration_test/desktop_hub_test.dart);
#  4. A approves it in People, then closes its window: the script checks the
#     app and its hub still run, that its hub.lock and autostart file are
#     there, and that a standalone camstead-hub refuses the same port;
#  5. B watches the pattern live through A's hub;
#  6. the watcher clicks the tray's Open and A's window comes back.
# From the repository root, in `nix develop .#rust` (the apps run in
# `nix develop .#desktop` on their own):
#   docs/qa/2026-10-26-desktop-hub/linux/as_hub.sh <out dir>
# The desktop hub uses 8443 and UDP 8555: nothing else may hold them.
set -uo pipefail
OUT=${1:?out dir}
ROOT=$(git rev-parse --show-toplevel)
HERE=$ROOT/docs/qa/2026-10-26-desktop-hub/linux
CLIENTS=$ROOT/docs/qa/2026-10-26-desktop-clients/linux
PRIV=$HERE/private
RTSP=${RTSP:-8674} ONVIF=${ONVIF:-18145}
FAKE=$ROOT/hub/target/debug/examples/fake_onvif_camera
HUB=$ROOT/hub/target/debug/camstead-hub
NAME="QA pattern"
# The apps run with homes of their own (headless.sh): FVM finds its SDKs
# in the real one.
export FVM_CACHE_PATH=${FVM_CACHE_PATH:-$HOME/fvm}
rm -rf "$PRIV"
mkdir -p "$PRIV" "$OUT/hub" "$OUT/client"
OUT=$(cd "$OUT" && pwd)
: > "$OUT/qa.txt"
: > "$OUT/hub/results.txt"
pids=()
# The apps run in process groups of their own (setsid): a failed run stops
# their whole trees, Xvfb and the app included.
groups=()
cleanup() {
  for g in "${groups[@]}"; do kill -- "-$g" 2>/dev/null; done
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
}
trap cleanup EXIT
# The repository and home folders stay out of what is committed.
say() { printf '%s\n' "$*" | sed "s|$ROOT|<repo>|g; s|$HOME|~|g" | tee -a "$OUT/qa.txt"; }
fail() { say "FAIL: $*"; exit 1; }
wait_for() { # <file> <pattern> <seconds>
  local end=$((SECONDS + $3))
  while [ $SECONDS -lt "$end" ]; do grep -q "$2" "$1" 2>/dev/null && return 0; sleep 1; done
  return 1
}

curl -sk -o /dev/null --max-time 2 https://127.0.0.1:8443/v1/hub && fail "something answers on 8443 already"
(cd "$ROOT/hub" && CARGO_INCREMENTAL=0 cargo build -q -p camstead-hub &&
  CARGO_INCREMENTAL=0 cargo build -q -p camstead-onvif --example fake_onvif_camera) || exit 1

# 1. The test pattern (H.264, main 1280x720 and sub 640x360).
printf 'logLevel: warn\nrtspAddress: 127.0.0.1:%s\nrtpAddress: :18988\nrtcpAddress: :18989\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\npaths:\n  all_others:\n' "$RTSP" > "$PRIV/mediamtx.yml"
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
wait_for "$PRIV/fake.log" listening 10 || fail "the fake camera didn't start"
say "1. a test pattern behind the fake ONVIF camera at 127.0.0.1:$ONVIF"

# B builds in its own copy of app/: one flutter build per project folder.
rsync -a --delete --exclude build --exclude .dart_tool "$ROOT/app/" "$PRIV/client-app/"

# 2. App A, the hub.
(cd "$ROOT/app" && exec setsid nix develop "$ROOT#desktop" -c "$CLIENTS/headless.sh" "$PRIV/home-hub" \
  bash "$HERE/hub_journey.sh" "$OUT/hub" "$PRIV" \
  --dart-define=LINK_FILE="$PRIV/link" --dart-define=CAMERA_HOST="127.0.0.1:$ONVIF" --dart-define=CAMERA="$NAME") \
  > "$PRIV/hub.log" 2>&1 &
hubrun=$!
groups+=($hubrun)
wait_for "$PRIV/hub.log" 'CAMSTEAD_STEP link written' 900 || fail "app A wrote no link (hub.log)"
say "2. app A is the hub: $(grep -o 'the hub after.*' "$OUT/hub/results.txt" | head -1)"
say "   its tray: $(grep '^SNI' "$PRIV/sni.log" | grep -v watcher | tr '\n' ';')"

# 3. App B asks to join with the link.
(cd "$PRIV/client-app" && SHOT_HOME="$PRIV/home-client" exec setsid nix develop "$ROOT#desktop" -c "$CLIENTS/shots.sh" "$OUT/client" \
  integration_test/desktop_hub_test.dart --dart-define=PAIR_URI="$(cat "$PRIV/link")" --dart-define=CAMERA="$NAME") \
  > "$PRIV/client.log" 2>&1 &
clientrun=$!
groups+=($clientrun)
wait_for "$PRIV/client.log" 'CAMSTEAD_STEP waiting' 900 || fail "app B never asked (client.log)"
say "3. app B asks to join and waits"

# 4. A approves it and closes its window.
wait_for "$PRIV/hub.log" 'CAMSTEAD_STEP hidden' 300 || fail "app A didn't approve and close (hub.log)"
say "4. $(grep -o 'asked to join.*' "$OUT/hub/results.txt"); approved in People; window closed"
kill -0 "$hubrun" 2>/dev/null && say "   app A still runs (its window hidden)" || fail "app A ended"
hub=$(curl -sk --max-time 3 https://127.0.0.1:8443/v1/hub)
say "   its hub answers on 8443: $(printf '%s' "$hub" | grep -o '"name":"[^"]*"' | head -1), $(printf '%s' "$hub" | grep -o '"cameraCount":[0-9]*')"
data=$PRIV/home-hub/.local/share/camstead/hub
[ -f "$data/hub.lock" ] && say "   hub.lock in $(basename "$(dirname "$data")")/hub (held by process $(cat "$data/hub.lock" 2>/dev/null))"
auto=$PRIV/home-hub/.config/autostart/com.mycamstead.app.desktop
[ -f "$auto" ] && say "   autostart: $(grep '^Exec=' "$auto")"
standalone=$("$HUB" --data-dir "$PRIV/standalone" --port 8443 --udp-port 18556 --no-cloud run 2>&1 | tail -1)
say "   a standalone hub on 8443: ${standalone##*Error: }"

# 5. B watches live through A's hub.
wait "$clientrun"
client=$?
say "5. app B: $(grep -E 'All tests passed|Some tests failed' "$PRIV/client.log" | tail -1)"
sed 's/^/   /' "$OUT/client/results.txt" | tee -a "$OUT/qa.txt"

# 6. The tray's Open brings A's window back.
touch "$PRIV/click-open"
wait "$hubrun"
status=$?
say "6. $(grep '^SNI clicked' "$PRIV/sni.log")"
say "   app A: $(grep -E 'All tests passed|Some tests failed' "$PRIV/hub.log" | tail -1)"
sed 's/^/   /' "$OUT/hub/results.txt" | tee -a "$OUT/qa.txt"
[ "$client" = 0 ] && [ "$status" = 0 ]
