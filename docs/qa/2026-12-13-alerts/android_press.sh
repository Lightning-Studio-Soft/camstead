#!/usr/bin/env bash
# Press a button of the alert showing in the shade, then watch 20 s for the
# notice it leaves (Android's lasts 15 s) and the hub's stored snooze (README.md):
#   DEV=emulator-5660 RUN=<hub folder> android_press.sh ["Snooze 1 hour"]
# NOHUB=1 skips the hub (it's down). Open the shade first:
#   adb -s $DEV shell cmd statusbar expand-notifications
here=$(cd "$(dirname "$0")" && pwd); dev=${DEV:-emulator-5660}; run=${RUN:-$PWD/run}
btn=${1:-Snooze 1 hour}; adb() { command adb -s "$dev" "$@"; }
python3 -I "$here/android_tap.py" "$btn" || exit 1
echo "pressed at $(date -u +%T)Z"
for i in $(seq 1 20); do
  sleep 1
  n=$(adb shell dumpsys notification --noredact | grep -A40 'pkg=com.mycamstead.app' |
    grep -E 'android.title=|android.text=' | tr -s ' ' | tr '\n' '|')
  s=hub-down; [ -z "$NOHUB" ] && s=$(python3 -I "$here/state.py" "$run/hub" "$run/owner.secret" "${DEVICE_NAME:-sdk_gphone64_x86_64}" 2>&1 | tail -n 1)
  echo "+${i}s notice: ${n:-none} | hub: $s"
done
echo "top activity: $(adb shell dumpsys activity activities | grep topResumedActivity | grep -o 'com[.a-z]*/[.A-Za-z]*')"
