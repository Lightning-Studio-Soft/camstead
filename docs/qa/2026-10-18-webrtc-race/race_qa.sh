#!/usr/bin/env bash
# Live view opened and closed over and over, counting app crashes: the
# flutter_webrtc transceiver race (README here). From the repo root, in
# `nix develop`, one step at a time:
#
#   race_qa.sh camera start|stop     test pattern on :18555, garden (HD) and garden_sub
#   race_qa.sh emulator64            an API 36 x86_64 AVD, booted on emulator-5596
#   race_qa.sh install <apk> [abi]   a fresh install (abi: armeabi-v7a forces 32-bit ARM)
#   race_qa.sh setup                 Phone only, then the test camera with both streams
#   race_qa.sh loop <out> <cycles>   open/close live view; crashes counted in <out>
#
# The 32-bit ARM emulator is ../2026-10-18-armv7/armv7_qa.sh's (`sdk`,
# `emulator`, on emulator-5594). DEV picks the device. Each cycle is one of
# three, in turn: open until "Live · Standard" and leave; open, switch to
# HD and back, and leave; leave mid-connect (0 to 2.9 s after the tap). After
# a crash the app is started again and the loop goes on. Nothing here but
# this script and the README is committed; the AVD and camera live in
# app/build (gitignored).
set -uo pipefail
ROOT=$(git rev-parse --show-toplevel)
DEV=${DEV:-emulator-5594}
APP=com.mycamstead.app
CAM=$ROOT/app/build/cam-race
AVD64=$ROOT/app/build/avd-race64
NAME64=camstead_race_api36
: "${ANDROID_HOME:?run inside nix develop}"
ADB=$ANDROID_HOME/platform-tools/adb
adb() { $ADB -s "$DEV" "$@" < /dev/null; }

# uiautomator nodes (Flutter's semantics): text|content-desc|x1 y1 x2 y2
nodes() {
  adb shell uiautomator dump /sdcard/ui.xml > /dev/null 2>&1
  adb shell cat /sdcard/ui.xml | tr '>' '\n' | grep -o '<node [^>]*' |
    sed -E 's/.*text="([^"]*)".*content-desc="([^"]*)".*bounds="\[([0-9]+),([0-9]+)\]\[([0-9]+),([0-9]+)\]".*/\1|\2|\3 \4 \5 \6/' |
    grep -v '^||'
}
now_ms() { echo $(( $(date +%s%N) / 1000000 )); }
pid() { adb shell pidof "$APP" | tr -d '\r'; }
# Center of the first node matching $1.
center() {
  local line x1 y1 x2 y2
  line=$(nodes | grep -E "$1" | head -1)
  [ -n "$line" ] || return 1
  read -r x1 y1 x2 y2 <<< "${line##*|}"
  echo "$(( (x1 + x2) / 2 )) $(( (y1 + y2) / 2 ))"
}
tap_node() {
  local xy
  xy=$(center "$1") || { echo "no $1" >&2; return 1; }
  # shellcheck disable=SC2086
  adb shell input tap $xy
}
# Waits up to $2 s for a node matching $1 while the app keeps its pid $3.
# Prints the wait in ms; returns 2 if the app died.
wait_node() {
  local start=$(now_ms) limit=$(( $2 * 1000 ))
  while [ $(( $(now_ms) - start )) -lt "$limit" ]; do
    [ "$(pid)" = "$3" ] || return 2
    nodes | grep -qE "$1" && { echo $(( $(now_ms) - start )); return 0; }
    sleep 0.2
  done
  return 1
}
# EditText fields in screen order: x y of each.
fields() {
  adb shell uiautomator dump /sdcard/ui.xml > /dev/null 2>&1
  adb shell cat /sdcard/ui.xml | tr '>' '\n' | grep -o '<node [^>]*class="android.widget.EditText"[^>]*' |
    sed -E 's/.*bounds="\[([0-9]+),([0-9]+)\]\[([0-9]+),([0-9]+)\]".*/\1 \2 \3 \4/' |
    while read -r x1 y1 x2 y2; do echo "$(( (x1 + x2) / 2 )) $(( (y1 + y2) / 2 ))"; done
}
# Why the process $1 died: its exception, the first frames, the abort.
crash_lines() {
  adb logcat -d -b all 2>/dev/null | awk -v p="$1" '$3 == p' |
    grep -E "has been disposed|Fatal error in|Check failed|FATAL EXCEPTION|Fatal signal|at (org\.webrtc|com\.cloudwebrtc)" |
    cut -c1-200 | head -10
}
# The race lost on the platform thread instead: the plugin answers the
# call with an error, and the app goes on.
lost_races() {
  adb logcat -d -b all 2>/dev/null | grep -c "MethodChannel#FlutterWebRTC.Method: java.lang.IllegalStateException"
}
# Back on the cameras list after a crash or a stuck screen.
relaunch() {
  adb shell am force-stop "$APP"
  adb shell am start -W -n "$APP/.MainActivity" > /dev/null
  for _ in $(seq 1 60); do nodes | grep -q '|Garden|\|Garden|' && return 0; sleep 0.5; done
  return 1
}

case "${1:-}" in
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
    # Keyframes as the E1 Pro: every 2 s on main, every 1 s on sub.
    ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=1280x720:rate=20" -c:v libx264 \
      -preset ultrafast -tune zerolatency -b:v 1500k -g 40 -keyint_min 40 -sc_threshold 0 \
      -pix_fmt yuv420p -f rtsp rtsp://127.0.0.1:18555/garden > "$CAM/ffmpeg-main.log" 2>&1 &
    echo $! >> "$CAM/pids"
    ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=640x360:rate=10" -c:v libx264 \
      -preset ultrafast -tune zerolatency -b:v 400k -g 10 -keyint_min 10 -sc_threshold 0 \
      -pix_fmt yuv420p -f rtsp rtsp://127.0.0.1:18555/garden_sub > "$CAM/ffmpeg-sub.log" 2>&1 &
    echo $! >> "$CAM/pids"
    sleep 3
    for p in garden garden_sub; do
      ffprobe -v error -rtsp_transport tcp -show_entries stream=codec_name,width,height -of csv=p=0 \
        "rtsp://127.0.0.1:18555/$p"
    done
    ;;
  emulator64)
    DEV=emulator-5596
    mkdir -p "$AVD64/$NAME64.avd"
    printf 'avd.ini.encoding=UTF-8\npath=%s\ntarget=android-36\n' "$AVD64/$NAME64.avd" > "$AVD64/$NAME64.ini"
    cat > "$AVD64/$NAME64.avd/config.ini" <<EOF
AvdId=$NAME64
avd.ini.displayname=$NAME64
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
image.sysdir.1=system-images/android-36/google_apis/x86_64/
tag.display=Google APIs
tag.id=google_apis
EOF
    ANDROID_AVD_HOME=$AVD64 "$ANDROID_HOME/emulator/emulator" -avd "$NAME64" -no-window -no-audio \
      -gpu swiftshader_indirect -port 5596 -no-snapshot -no-boot-anim > "$AVD64/emulator.log" 2>&1 &
    for _ in $(seq 1 150); do
      [ "$(adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ] && break
      sleep 2
    done
    adb shell getprop ro.product.cpu.abilist
    ;;
  install)
    apk=${2:?apk}
    adb uninstall "$APP" > /dev/null 2>&1
    if [ -n "${3:-}" ]; then adb install --abi "$3" "$apk"; else adb install "$apk"; fi
    adb shell dumpsys package "$APP" | grep primaryCpuAbi
    ;;
  setup)
    adb shell am start -W -n "$APP/.MainActivity" | grep TotalTime
    for _ in $(seq 1 60); do nodes | grep -q "Phone only" && break; sleep 0.5; done
    tap_node '\|Phone only\|' || exit 1
    for _ in $(seq 1 120); do nodes | grep -q '|Other camera|' && break; sleep 0.5; done
    tap_node '\|Other camera\|' || exit 1
    sleep 2
    mapfile -t f < <(fields)
    echo "fields: ${#f[@]} (${f[*]})"
    # Main link, Standard link, username, password, name.
    # shellcheck disable=SC2086
    { adb shell input tap ${f[0]}; adb shell input text "rtsp://10.0.2.2:18555/garden"; }
    # shellcheck disable=SC2086
    { adb shell input tap ${f[1]}; adb shell input text "rtsp://10.0.2.2:18555/garden_sub"; }
    adb shell input keyevent KEYCODE_ESCAPE
    sleep 1
    mapfile -t f < <(fields)
    # shellcheck disable=SC2086
    { adb shell input tap ${f[${#f[@]}-1]}; adb shell input text "Garden"; }
    adb shell input keyevent KEYCODE_ESCAPE
    sleep 1
    tap_node '\|Add camera\|' || exit 1
    for _ in $(seq 1 120); do nodes | grep -q 'is ready' && break; sleep 0.5; done
    nodes | grep -E 'is ready|Done|Cameras' | head -3
    tap_node '\|Done\|' || adb shell input tap 539 1467
    sleep 4
    # The app lock offer, the first time.
    tap_node '\|Not now\|' || true
    sleep 2
    nodes | grep -q 'Garden' && echo "setup: on the cameras list" || { echo "FAIL: no Garden"; nodes | head -20; exit 1; }
    ;;
  loop)
    out=${2:?out dir}; cycles=${3:-30}
    mkdir -p "$out"
    csv=$out/cycles.csv
    echo "cycle,kind,result,live_ms,hd_ms,note" > "$csv"
    adb logcat -b all -c
    nodes | grep -q 'Garden' || relaunch || { echo "FAIL: not on the cameras list"; exit 1; }
    crashes=0 stuck=0 races=0
    for i in $(seq 1 "$cycles"); do
      kind=$(( (i - 1) % 3 ))   # 0 plain, 1 HD, 2 leave mid-connect
      p=$(pid)
      xy=$(center '\|Garden\||^Garden\|') || { relaunch; xy=$(center '\|Garden\||^Garden\|'); }
      # shellcheck disable=SC2086
      adb shell input tap $xy
      live='' hd='' note=''
      result=ok
      case $kind in
        0|1)
          live=$(wait_node 'Live · (Standard|HD)' 30 "$p"); rc=$?
          if [ $rc -eq 2 ]; then result=crash
          elif [ $rc -ne 0 ]; then result=no_video
          elif [ $kind -eq 1 ]; then
            if tap_node 'Switch to (HD|standard)'; then
              hd=$(wait_node 'Live · HD' 30 "$p"); rc=$?
              [ $rc -eq 2 ] && result=crash
              [ $rc -eq 1 ] && result=no_hd
              if [ $rc -eq 0 ]; then
                tap_node 'Switch to (HD|standard)' && { wait_node 'Live · Standard' 30 "$p" > /dev/null; rc=$?; }
                [ $rc -eq 2 ] && result=crash
              fi
            else
              note=no_hd_button
            fi
          fi
          ;;
        2)
          sleep "$(( RANDOM % 28 / 10 )).$(( RANDOM % 10 ))"
          [ "$(pid)" = "$p" ] || result=crash
          ;;
      esac
      if [ "$result" != crash ]; then
        adb shell input keyevent KEYCODE_BACK
        if ! wait_node '\|Garden\||^Garden\|' 15 "$p" > /dev/null; then
          [ "$(pid)" = "$p" ] && result=${result}_stuck || result=crash
        fi
        # A crash a moment after closing counts for this cycle.
        sleep 1
        [ "$(pid)" = "$p" ] || result=crash
      fi
      if [ "$result" = crash ]; then
        crashes=$((crashes + 1))
        { echo "== cycle $i (kind $kind, pid $p)"; crash_lines "$p"; } >> "$out/crashes.txt"
        note=$(crash_lines "$p" | grep -m1 "has been disposed" | sed 's/.*Exception: //' | tr ',' ';')
        adb logcat -d -b all > "$out/logcat_crash_$i.txt" 2>/dev/null
        races=$((races + $(lost_races)))
        adb logcat -b all -c
        relaunch || { echo "FAIL: the app didn't come back"; break; }
      elif [[ $result == *stuck* ]]; then
        stuck=$((stuck + 1)); relaunch
      fi
      echo "$i,$kind,$result,$live,$hd,$note" | tee -a "$csv"
    done
    races=$((races + $(lost_races)))
    echo "cycles $cycles, crashes $crashes, stuck $stuck, races lost on the platform thread $races" |
      tee "$out/summary.txt"
    ;;
  *)
    sed -n '2,19p' "$0"; exit 2 ;;
esac
