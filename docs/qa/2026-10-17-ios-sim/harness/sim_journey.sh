#!/bin/zsh
# One journey on the Mac's iOS Simulator, against the real camera:
#   sim_journey.sh <name> <integration_test/…dart> [flutter test args…]
# 1. removes the app (a fresh install, Phone only from scratch);
# 2. reads the camera (cam_state.sh) and counts the Simulator's Photos;
# 3. runs app/tool/capture_shots.sh (screenshots and CAMSTEAD_RESULT lines
#    into private/<name>/; `flutter test` uninstalls the app at the end);
# 4. reads the camera again and diffs, counts Photos again.
# Log: private/<name>.log; exit code: private/<name>.exit. Run it under the
# camera lock (locked_sim.sh on the Linux machine). The frames show a real
# camera's picture: they stay in private/ (gitignored).
# The camera's login, CAM_USER (default admin) and CAM_PASS (default empty:
# the factory login), comes in the environment (locked_sim.sh sends it on
# ssh's stdin); the camera reads use it, and the journey gets it as
# --dart-define-from-file (a 0600 file in private/, deleted at the end), so
# neither the log nor a command line holds the password.
set -u
name=$1; target=$2; shift 2
# One journey file, never a folder: `flutter test integration_test/` would
# run every journey, some of them against the camera.
if [[ $name == *[^A-Za-z0-9_.-]* || $target != integration_test/*_test.dart || ! -f $HOME/dev/camstead/app/$target ]]; then
  echo "refused: name '$name', target '$target' (one integration_test/*_test.dart file)" >&2
  [[ $name == *[^A-Za-z0-9_.-]* ]] || echo 64 > $HOME/dev/camstead/docs/qa/2026-10-17-ios-sim/private/$name.exit
  exit 64
fi

Q=$HOME/dev/camstead/docs/qa/2026-10-17-ios-sim
P=$Q/private
OUT=$P/$name
mkdir -p $OUT
rm -f $P/$name.exit
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer LANG=en_US.UTF-8
export PATH=$HOME/fvm/versions/3.47.5/bin:/opt/homebrew/bin:$PATH
# UDID, or the Simulator named "Camstead QA".
U=${UDID:-$(xcrun simctl list devices | grep -m1 'Camstead QA' | grep -oE '[0-9A-F-]{36}')}
[[ -n $U ]] || { echo "no Simulator named \"Camstead QA\": set UDID" | tee $P/$name.log >&2; echo 65 > $P/$name.exit; exit 65; }
DCIM=$HOME/Library/Developer/CoreSimulator/Devices/$U/data/Media/DCIM
photos() { find $DCIM -type f 2>/dev/null | wc -l | tr -d ' '; }
login=$P/$name.login.json
trap 'rm -f $login' EXIT
(umask 077; jq -cn '{CAM_USER: ((env.CAM_USER // "") | if . == "" then "admin" else . end), CAM_PASS: (env.CAM_PASS // "")}' > $login)
rc=99
for a in "$@"; do [[ $a == --dart-define=CAM_HOST=* ]] && CAM_HOST=${a##*=}; done
: ${CAM_HOST:?pass --dart-define=CAM_HOST=<camera address>}
{
  echo "== $(date '+%F %T') $name: $target $*"
  xcrun simctl uninstall $U com.mycamstead.app 2>/dev/null
  $Q/harness/cam_state.sh $OUT/state_before.json $CAM_HOST
  p0=$(photos)
  touch $OUT/.start
  cd $HOME/dev/camstead/app && tool/capture_shots.sh $U $OUT $target --dart-define-from-file=$login "$@"
  rc=$?
  p1=$(photos)
  $Q/harness/cam_state.sh $OUT/state_after.json $CAM_HOST
  echo "photos in the Simulator: $p0 before, $p1 after"
  find $DCIM -type f -newer $OUT/.start -exec ls -l {} \; 2>/dev/null
  if diff <(jq -S . $OUT/state_before.json) <(jq -S . $OUT/state_after.json) > $OUT/state.diff; then
    echo "camera state: identical before and after"
  else
    echo "camera state DIFFERS:"; cat $OUT/state.diff
  fi
  echo "== $(date '+%F %T') exit $rc"
} > $P/$name.log 2>&1
echo $rc > $P/$name.exit
