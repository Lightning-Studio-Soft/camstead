#!/usr/bin/env bash
# The ring sound on the Android emulator (ADR 0119): runs
# integration_test/ring_sound_test.dart, grants POST_NOTIFICATIONS while it
# runs, and when the ring shows, records the channel and what played.
#   docs/qa/2026-12-05-v1/ring-sound/android.sh DEVICE OUT
# Inside the dev shell, from anywhere; under app/tool/lock.sh emulator.
set -euo pipefail
dev="$1"; out="$2"
app="$(cd "$(dirname "$0")/../../../../app" && pwd)"
mkdir -p "$out"
adb() { command adb -s "$dev" "$@"; }
adb logcat -c
( until adb shell pm grant com.mycamstead.app android.permission.POST_NOTIFICATIONS 2>/dev/null; do sleep 1; done ) &
grant=$!
cd "$app"
export TMPDIR="$app/build/tmp"; mkdir -p "$TMPDIR"
fvm flutter test integration_test/ring_sound_test.dart -d "$dev" > "$out/test.log" 2>&1 &
run=$!
until grep -q RING_SOUND_SHOWN "$out/test.log" 2>/dev/null || ! kill -0 $run 2>/dev/null; do sleep 1; done
if grep -q RING_SOUND_SHOWN "$out/test.log"; then
  sleep 2
  adb shell dumpsys notification --noredact | grep -n "doorbell\." | cut -c1-600 > "$out/dumpsys-ring.txt"
  adb shell cmd statusbar expand-notifications; sleep 2
  adb exec-out screencap -p > "$out/shade.png"
  adb shell cmd statusbar collapse
fi
status=0; wait $run || status=$?
kill $grant 2>/dev/null || true
adb logcat -d | grep -n "RingtonePlayer\|ringsound\|camstead-ring" > "$out/logcat-ring.txt"
# Only the results, without this machine's paths (the privacy check).
grep -E '^[0-9]{2}:[0-9]{2} \+|RING_SOUND|All tests|failed' "$out/test.log" \
  | sed -E 's#/(home|Users)/[^ ]*/app/#app/#g' > "$out/results.txt"
rm "$out/test.log"
echo "test exit $status"
exit $status
