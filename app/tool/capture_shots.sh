#!/usr/bin/env bash
# Runs an integration test on DEVICE and saves a device screenshot every time
# the test prints "CAMSTEAD_SHOT <name>" (integration_test/support.dart).
# Lines with CAMSTEAD_RESULT are collected into <out dir>/results.txt;
# "CAMSTEAD_KEY <keycode>" presses that key on an Android device.
# DEVICE is an adb serial (Android) or an iOS Simulator UDID (macOS).
#   tool/capture_shots.sh <device> <out dir> <test file> [flutter test args…]
set -uo pipefail
device="$1"; out="$2"; target="$3"; shift 3
mkdir -p "$out"
: > "$out/results.txt"

ios=false
if command -v xcrun >/dev/null && xcrun simctl list devices 2>/dev/null | grep -q "($device)"; then
  ios=true
fi

# QR scanning asks for the camera, push for notifications, New camera for
# location (the Wi-Fi name) and Bluetooth, Download for Photos (add only):
# grant them as soon as the test installs the app, so no permission prompt
# covers the screens.
if $ios; then
  xcrun simctl privacy "$device" grant camera com.mycamstead.app >/dev/null 2>&1 || true
  xcrun simctl privacy "$device" grant location com.mycamstead.app >/dev/null 2>&1 || true
  xcrun simctl privacy "$device" grant photos-add com.mycamstead.app >/dev/null 2>&1 || true
  granter=
else
  (
    for _ in $(seq 1 300); do
      if adb -s "$device" shell pm list packages 2>/dev/null | grep -q "package:com.mycamstead.app$"; then
        if adb -s "$device" shell pm grant com.mycamstead.app android.permission.CAMERA 2>/dev/null; then
          for p in POST_NOTIFICATIONS ACCESS_FINE_LOCATION ACCESS_COARSE_LOCATION BLUETOOTH_SCAN BLUETOOTH_CONNECT; do
            adb -s "$device" shell pm grant com.mycamstead.app android.permission.$p 2>/dev/null
          done
          break
        fi
      fi
      sleep 1
    done
  ) < /dev/null &
  granter=$!
fi
trap '[ -n "$granter" ] && kill $granter 2>/dev/null || true' EXIT

shoot() {
  if $ios; then
    xcrun simctl io "$device" screenshot "$1" >/dev/null 2>&1 < /dev/null
  else
    # SHOT_DISPLAY: which screen on a device with several (a folded
    # foldable: `adb shell dumpsys SurfaceFlinger --display-id`).
    adb -s "$device" exec-out screencap -p ${SHOT_DISPLAY:+-d "$SHOT_DISPLAY"} > "$1" < /dev/null
  fi
}

flutter test "$target" -d "$device" "$@" 2>&1 | while IFS= read -r line; do
  printf '%s\n' "$line"
  case "$line" in
    *CAMSTEAD_SHOT*)
      name="${line##*CAMSTEAD_SHOT }"
      name="${name//[^A-Za-z0-9_.-]/}"
      shoot "$out/$name.png"
      ;;
    *CAMSTEAD_RESULT*)
      printf '%s\n' "${line##*CAMSTEAD_RESULT }" >> "$out/results.txt"
      ;;
    *CAMSTEAD_KEY*)
      # A key press the app can't make itself (Android only): BACK (4)
      # closes a system share sheet over the app (pressKey in support.dart).
      key="${line##*CAMSTEAD_KEY }"
      key="${key//[^0-9]/}"
      if ! $ios && [ -n "$key" ]; then
        adb -s "$device" shell input keyevent "$key" < /dev/null
      fi
      ;;
  esac
done
exit "${PIPESTATUS[0]}"
