#!/bin/zsh
# One journey on a real iPhone (USB), from the Mac's copy of app/:
#   run_journey.sh <name> <integration_test/…dart> [flutter test args…]
# Like app/tool/capture_shots.sh, but for a physical iPhone: each
# "CAMSTEAD_SHOT <n>" saves <name>/<n>.png with `devicectl device capture
# screenshot`; CAMSTEAD_RESULT lines go to <name>/results.txt. The log is
# <name>.log, the exit code <name>.exit. Development signing comes from the
# keychain in KC (unlocked for this run only). FLUTTER_CMD=drive switches to
# `flutter drive` (Wi-Fi). The frames show a real camera's picture: they stay
# here, out of git. The camera's login, CAM_USER (default admin) and CAM_PASS
# (default empty: the factory login), comes in the environment
# (locked_run.sh) and reaches the journey as --dart-define-from-file (a
# 0600 file here, deleted at the end): the log names only the file.
set -u
name=$1; target=$2; shift 2
UDID=${UDID:?the iPhone UDID, from xcrun devicectl list devices}
KC=${KC:?a folder with review.keychain-db and its keychain-password file}
OUT=$HOME/dev/camstead/docs/qa/2026-10-17-iphone/private
mkdir -p "$OUT/$name"
rm -f "$OUT/$name.exit"
: > "$OUT/$name/results.txt"
security unlock-keychain -p "$(cat "$KC/keychain-password")" "$KC/review.keychain-db" || { echo 97 > "$OUT/$name.exit"; exit 97; }
cd "$HOME/dev/camstead/app" || exit 98
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer LANG=en_US.UTF-8 PATH=/opt/homebrew/bin:$PATH
login=$OUT/$name.login.json
trap 'rm -f "$login"' EXIT
(umask 077; jq -cn '{CAM_USER: ((env.CAM_USER // "") | if . == "" then "admin" else . end), CAM_PASS: (env.CAM_PASS // "")}' > "$login") ||
  { echo 96 > "$OUT/$name.exit"; exit 96; }
if [[ ${FLUTTER_CMD:-test} == drive ]]; then
  cmd=(drive --driver=test_driver/integration_test.dart --target=$target --publish-port)
else
  cmd=(test $target)
fi
echo "== $(date '+%F %T') flutter ${cmd[*]} -d $UDID --dart-define-from-file=$login $*"
"$HOME/fvm/versions/3.47.5/bin/flutter" "${cmd[@]}" -d "$UDID" --dart-define-from-file="$login" "$@" 2>&1 | while IFS= read -r line; do
  print -r -- "$line"
  case $line in
    *CAMSTEAD_SHOT*)
      n=${line##*CAMSTEAD_SHOT }; n=${n//[^A-Za-z0-9_.-]/}
      xcrun devicectl device capture screenshot --device "$UDID" --destination "$OUT/$name/$n.png" >/dev/null 2>&1 </dev/null &
      ;;
    *CAMSTEAD_RESULT*)
      print -r -- "${line##*CAMSTEAD_RESULT }" >> "$OUT/$name/results.txt"
      ;;
  esac
done
rc=${pipestatus[1]}
wait
security lock-keychain "$KC/review.keychain-db"
echo "== $(date '+%F %T') exit $rc"
echo "$rc" > "$OUT/$name.exit"
