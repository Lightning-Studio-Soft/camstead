#!/usr/bin/env bash
# The app's live view on a Linux with no sound server, then with one
# (README here). The test cameras of ../linux/cameras.sh (the pattern
# camera has a 1 kHz tone, G.711), then integration_test/no_sound_live_test.dart
# three times on one home, each in its own headless session (test.sh):
#   1. no sound server: Welcome → This computer, the camera, live;
#   2. no sound server, the app started again: it opens the last camera;
#   3. a sound server back (PulseAudio, null sink), started again: Sound.
# In `nix develop .#rust` from the repository root, after `cargo build -p
# camstead-onvif --example fake_onvif_camera` in hub/ and
# `app/tool/build_native.sh linux`:
#   docs/qa/2026-12-05-v1-final/linux-audio/live.sh [runs, default "1 2 3"]
# The desktop hub takes 8443 and UDP 8555, the cameras 18454 to 18467.
set -uo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
PRIV=$HERE/private
mkdir -p "$PRIV" "$HERE/shots"
curl -sk -o /dev/null --max-time 2 https://127.0.0.1:8443/v1/hub && { echo "something answers on 8443" >&2; exit 1; }
"$HERE/../linux/cameras.sh" "$PRIV/cams" start > "$PRIV/cams.txt" || exit 1
trap '"$HERE/../linux/cameras.sh" "$PRIV/cams" stop' EXIT
RUNS=${1:-1 2 3}
case " $RUNS " in *" 1 "*) rm -rf "$PRIV/live-home" ;; esac
run() { # <log name> <NO_SOUND value> <dart defines…>
  local name=$1 nosound=$2; shift 2
  NO_SOUND=$nosound APP_HOME="$PRIV/live-home" "$HERE/test.sh" "$PRIV/$name.log" no_sound_live_test.dart \
    --dart-define=SHOT_DIR="$HERE/shots" "$@"
  local s=$?
  printf '%s: exit %s\n' "$name" "$s"
  grep -a 'CAMSTEAD_RESULT' "$PRIV/$name.log" | sed 's/^.*CAMSTEAD_RESULT /   /'
  grep -aE 'All tests passed|Some tests failed' "$PRIV/$name.log" | tail -1 | sed 's/^/   /'
  return $s
}
status=0
for r in $RUNS; do
  case $r in
    1) run 1-first-no-sound 1 --dart-define=CAMERA_HOST=127.0.0.1:18465 ;;
    2) run 2-restart-no-sound 1 --dart-define=RESTARTED=true ;;
    3) run 3-restart-sound "" --dart-define=RESTARTED=true ;;
  esac || status=1
done
exit $status
