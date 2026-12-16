#!/usr/bin/env bash
# Phone only as a 32-bit ARM app (armeabi-v7a), on an x86_64 machine: an
# API 30 x86_64 emulator image, whose ARM translation (libndk_translation)
# runs armeabi-v7a apps, and the app installed with only its 32-bit ARM
# code. From the repo root, in `nix develop`, one step at a time:
#
#   armv7_qa.sh sdk               the API 30 image, into a throwaway SDK root
#   armv7_qa.sh emulator          a hand-written AVD, booted on emulator-5594
#   armv7_qa.sh camera start|stop a test-pattern RTSP camera on :18555
#   armv7_qa.sh build             `make native`, then a profile APK, android-arm only
#   armv7_qa.sh install           a fresh install, forced to armeabi-v7a
#   armv7_qa.sh journey <out>     Phone only → RTSP camera → live view, timed
#   armv7_qa.sh inspect           the hub's log, the app's ABI, translation
#
# nixpkgs' avdmanager sees only its own SDK and the image's own emulator
# needs X11 libraries NixOS doesn't have, so the AVD is written by hand and
# nixpkgs' emulator runs it. Nothing here is committed but this script and
# the README; the SDK root, AVD and camera live in app/build (gitignored).
set -uo pipefail
ROOT=$(git rev-parse --show-toplevel)
SDK=${SDK:-$ROOT/app/build/sdk-armv7}
AVD=${AVD:-$ROOT/app/build/avd-armv7}
CAM=$ROOT/app/build/cam-armv7
DEV=${DEV:-emulator-5594}
APP=com.mycamstead.app
NAME=camstead_api30_arm
: "${ANDROID_HOME:?run inside nix develop}"
ADB=$ANDROID_HOME/platform-tools/adb
EMULATOR=$(readlink -f "$ANDROID_HOME/emulator")

# uiautomator nodes (Flutter's semantics): text|content-desc|x1 y1 x2 y2
nodes() {
  $ADB -s "$DEV" shell uiautomator dump /sdcard/ui.xml > /dev/null 2>&1
  $ADB -s "$DEV" shell cat /sdcard/ui.xml | tr '>' '\n' | grep -o '<node [^>]*' |
    sed -E 's/.*text="([^"]*)".*content-desc="([^"]*)".*bounds="\[([0-9]+),([0-9]+)\]\[([0-9]+),([0-9]+)\]".*/\1|\2|\3 \4 \5 \6/' |
    grep -v '^||'
}
now_ms() { echo $(( $(date +%s%N) / 1000000 )); }
wait_for() {
  for _ in $(seq 1 120); do nodes | grep -qiE "$1" && return 0; sleep 0.5; done
  echo "FAIL: no $1"; return 1
}
# Taps the first node matching $1 (or x,y), then waits for a node matching $2.
step() {
  local what=$1 until=$2 x y line start
  if [[ $what == *,* ]]; then
    x=${what%,*}; y=${what#*,}
  else
    line=$(nodes | grep -iE "$what" | head -1)
    [ -n "$line" ] || { echo "FAIL: nothing matches $what"; return 1; }
    read -r x1 y1 x2 y2 <<< "${line##*|}"
    x=$(( (x1 + x2) / 2 )); y=$(( (y1 + y2) / 2 ))
  fi
  start=$(now_ms)
  $ADB -s "$DEV" shell input tap "$x" "$y"
  for _ in $(seq 1 240); do
    if nodes | grep -qiE "$until"; then
      echo "$(( $(now_ms) - start )) ms"; return 0
    fi
    sleep 0.25
  done
  echo "FAIL: no $until"; return 1
}

case "${1:-}" in
  sdk)
    mkdir -p "$SDK"
    sdkm=$(ls "$ANDROID_HOME"/cmdline-tools/*/bin/sdkmanager | head -1)
    yes | "$sdkm" --sdk_root="$SDK" --licenses > /dev/null 2>&1
    "$sdkm" --sdk_root="$SDK" "system-images;android-30;google_apis;x86_64" | tail -1
    rm -rf "$SDK/emulator"
    ln -sfn "$EMULATOR" "$SDK/emulator"
    ln -sfn "$ANDROID_HOME/platform-tools" "$SDK/platform-tools"
    mkdir -p "$SDK/platforms"
    grep abilist= "$SDK/system-images/android-30/google_apis/x86_64/build.prop"
    ;;
  emulator)
    mkdir -p "$AVD/$NAME.avd"
    printf 'avd.ini.encoding=UTF-8\npath=%s\ntarget=android-30\n' "$AVD/$NAME.avd" > "$AVD/$NAME.ini"
    cat > "$AVD/$NAME.avd/config.ini" <<EOF
AvdId=$NAME
avd.ini.displayname=$NAME
avd.ini.encoding=UTF-8
PlayStore.enabled=false
abi.type=x86_64
hw.cpu.arch=x86_64
hw.cpu.ncore=4
hw.ramSize=3072
disk.dataPartition.size=6G
hw.lcd.density=440
hw.lcd.width=1080
hw.lcd.height=2280
hw.gpu.enabled=yes
hw.gpu.mode=swiftshader_indirect
hw.keyboard=yes
image.sysdir.1=system-images/android-30/google_apis/x86_64/
tag.display=Google APIs
tag.id=google_apis
EOF
    ANDROID_HOME=$SDK ANDROID_SDK_ROOT=$SDK ANDROID_AVD_HOME=$AVD \
      "$SDK/emulator/emulator" -avd "$NAME" -no-window -no-audio -gpu swiftshader_indirect \
      -port "${DEV#emulator-}" -no-snapshot -no-boot-anim > "$AVD/emulator.log" 2>&1 &
    for _ in $(seq 1 150); do
      [ "$($ADB -s "$DEV" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ] && break
      sleep 2
    done
    $ADB -s "$DEV" shell getprop ro.product.cpu.abilist
    ;;
  camera)
    mkdir -p "$CAM"
    if [ "${2:-}" = stop ]; then
      [ -f "$CAM/pids" ] && xargs -r kill < "$CAM/pids" 2>/dev/null
      rm -f "$CAM/pids"; echo "test camera stopped"; exit 0
    fi
    printf 'logLevel: warn\nrtspAddress: :18555\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\napi: no\npaths:\n  all_others:\n' > "$CAM/mediamtx.yml"
    (cd "$CAM" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$CAM/mediamtx.log" 2>&1 &
    echo $! > "$CAM/pids"
    sleep 4
    ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=1280x720:rate=20" -c:v libx264 \
      -preset ultrafast -tune zerolatency -b:v 1500k -g 40 -keyint_min 40 -sc_threshold 0 \
      -pix_fmt yuv420p -f rtsp rtsp://127.0.0.1:18555/garden > "$CAM/ffmpeg.log" 2>&1 &
    echo $! >> "$CAM/pids"
    sleep 3
    ffprobe -v error -rtsp_transport tcp -show_entries stream=codec_name,width,height -of csv=p=0 \
      rtsp://127.0.0.1:18555/garden
    ;;
  build)
    cd "$ROOT/app" || exit 1
    export TMPDIR=$ROOT/app/build/tmp JAVA_TOOL_OPTIONS=-Djava.io.tmpdir=$ROOT/app/build/tmp/java
    mkdir -p "$TMPDIR/java"
    make env native || exit 1
    tool/lock.sh gradle fvm flutter build apk --profile --target-platform android-arm \
      --dart-define-from-file=env/local.json || exit 1
    unzip -l build/app/outputs/flutter-apk/app-profile.apk | grep -E "lib/.*/(libflutter|libapp|libcamstead_embed)"
    ;;
  install)
    $ADB -s "$DEV" uninstall "$APP" > /dev/null 2>&1
    # Plugins ship x86_64 libraries too: without --abi the phone would pick
    # x86_64, where this APK has no Flutter.
    $ADB -s "$DEV" install --abi armeabi-v7a "$ROOT/app/build/app/outputs/flutter-apk/app-profile.apk"
    $ADB -s "$DEV" shell dumpsys package "$APP" | grep primaryCpuAbi
    ;;
  journey)
    out=${2:?out dir}
    mkdir -p "$out"
    shot() { $ADB -s "$DEV" exec-out screencap -p > "$out/$1.png"; }
    $ADB -s "$DEV" shell am start -W -n "$APP/.MainActivity" | grep TotalTime
    sleep 3
    nodes | grep -q "Phone only" || { echo "FAIL: no Phone only on Welcome"; exit 1; }
    shot 01_welcome
    echo "Phone only to Add a camera: $(step '\|Phone only\|' 'Add a camera')"
    # The search for cameras first.
    wait_for '\|Other camera\|' || exit 1
    shot 02_add_camera
    step '\|Other camera\|' 'Camera stream' > /dev/null || exit 1
    $ADB -s "$DEV" shell input tap 539 503
    $ADB -s "$DEV" shell input text "rtsp://10.0.2.2:18555/garden"
    $ADB -s "$DEV" shell input tap 539 1180
    $ADB -s "$DEV" shell input text "Garden"
    shot 03_rtsp
    echo "camera added: $(step '\|Add camera\|' 'is ready')"
    shot 04_added
    $ADB -s "$DEV" shell input tap 539 1467
    sleep 4
    # The app lock offer, the first time: Not now.
    $ADB -s "$DEV" shell input tap 539 1887
    sleep 2
    shot 05_cameras
    pid=$($ADB -s "$DEV" shell pidof "$APP" | tr -d '\r')
    start=$(now_ms)
    $ADB -s "$DEV" shell input tap 291 735
    for _ in $(seq 1 60); do
      [ "$($ADB -s "$DEV" shell pidof "$APP" | tr -d '\r')" = "$pid" ] ||
        { echo "FAIL: the app died $(( $(now_ms) - start )) ms after opening live view"; \
          $ADB -s "$DEV" logcat -d | grep -E "Fatal error in|Check failed|IllegalStateException" | head -3; exit 1; }
      nodes | grep -q "Live · Standard" && break
      sleep 0.5
    done
    echo "live view: $(( $(now_ms) - start )) ms"
    sleep 4
    shot 06_live
    ;;
  inspect)
    $ADB -s "$DEV" root > /dev/null; sleep 2
    $ADB -s "$DEV" shell dumpsys package "$APP" | grep primaryCpuAbi
    pid=$($ADB -s "$DEV" shell pidof "$APP" | tr -d '\r')
    $ADB -s "$DEV" shell cat "/proc/$pid/maps" | grep -c libndk_translation
    $ADB -s "$DEV" shell cat "/data/data/$APP/files/phone-hub.log" | cut -c1-200 |
      grep -E "phone hub started|camera added|streaming|session opened|viewer streaming|panicked|ERROR"
    ;;
  *)
    sed -n '2,20p' "$0"; exit 2 ;;
esac
