#!/usr/bin/env bash
# The live grid (ADR 0047) on an Android emulator, in Phone only, with four
# test-pattern cameras (README here). From the repo root, in `nix develop`,
# one step at a time:
#
#   live_grid_qa.sh camera start|stop   4 test patterns on :18575, each with HD and Standard
#   live_grid_qa.sh emulator            an API 36 x86_64 AVD, booted on emulator-5590
#   live_grid_qa.sh install <apk>       a fresh install (a profile build, android-x64)
#   live_grid_qa.sh setup               Phone only, then the four cameras
#   live_grid_qa.sh journey <out>       grid live, a tile and back, picker, background
#   live_grid_qa.sh loop <out> <n>      open and close the grid n times, counting crashes
#   live_grid_qa.sh frames <out>        what each tile decoded, from the app's log
#   live_grid_qa.sh emulator-stop       stops emulator-5590
#
# DEV picks the device (emulator-5590). Every step drives the real app
# through uiautomator. A crash is a new app pid, or a fatal signal in
# logcat. Nothing here is committed but this script, the README and the
# screenshots (test patterns only); the AVD and the camera live in
# app/build (gitignored). Run journey and loop under the emulator lock:
# `app/tool/lock.sh emulator docs/qa/2026-10-18-live-grid/live_grid_qa.sh …`.
set -uo pipefail
ROOT=$(git rev-parse --show-toplevel)
DEV=${DEV:-emulator-5590}
PORT=${PORT:-5590}
APP=com.mycamstead.app
CAM=$ROOT/app/build/cam-grid
AVD=$ROOT/app/build/avd-grid
NAME=camstead_grid_api36
RTSP=18575
NAMES=(Garden Porch Drive Shed)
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
# Waits up to $2 s for $1 (a grep -E pattern) while the app keeps pid $3;
# prints the wait in ms. 1: timed out, 2: the app died.
wait_node() {
  local start limit
  start=$(now_ms); limit=$(( $2 * 1000 ))
  while [ $(( $(now_ms) - start )) -lt "$limit" ]; do
    [ -z "${3:-}" ] || [ "$(pid)" = "$3" ] || return 2
    nodes | grep -qE "$1" && { echo $(( $(now_ms) - start )); return 0; }
    sleep 0.2
  done
  return 1
}
# Tiles whose semantics say "<name>, Live".
live_tiles() { nodes | grep -cE '\|[A-Za-z]+, Live\|'; }
# Waits up to $1 s for all four tiles to play (app pid $2); prints ms.
wait_live() {
  local start limit
  start=$(now_ms); limit=$(( $1 * 1000 ))
  while [ $(( $(now_ms) - start )) -lt "$limit" ]; do
    [ "$(pid)" = "$2" ] || return 2
    [ "$(live_tiles)" -ge 4 ] && { echo $(( $(now_ms) - start )); return 0; }
    sleep 0.2
  done
  return 1
}
fields() {
  adb shell uiautomator dump /sdcard/ui.xml > /dev/null 2>&1
  adb shell cat /sdcard/ui.xml | tr '>' '\n' | grep -o '<node [^>]*class="android.widget.EditText"[^>]*' |
    sed -E 's/.*bounds="\[([0-9]+),([0-9]+)\]\[([0-9]+),([0-9]+)\]".*/\1 \2 \3 \4/' |
    while read -r x1 y1 x2 y2; do echo "$(( (x1 + x2) / 2 )) $(( (y1 + y2) / 2 ))"; done
}
crash_lines() {
  adb logcat -d -b all 2>/dev/null | awk -v p="$1" '$3 == p' |
    grep -E "has been disposed|Fatal error in|Check failed|FATAL EXCEPTION|Fatal signal|at (org\.webrtc|com\.cloudwebrtc)" |
    cut -c1-200 | head -10
}
shot() { adb exec-out screencap -p > "$1"; }
# Lines of the phone hub's own log matching $1.
hub_count() { adb shell run-as "$APP" cat files/phone-hub.log | grep -c "$1"; }
# The cameras tab: its grid button, and not the grid itself (Pick cameras).
on_cameras() {
  local n
  n=$(nodes)
  grep -q '|Live grid|' <<< "$n" && ! grep -q 'Pick cameras' <<< "$n"
}
# Waits up to $1 s for the cameras tab while the app keeps pid $2.
wait_cameras() {
  local start
  start=$(now_ms)
  while [ $(( $(now_ms) - start )) -lt $(( $1 * 1000 )) ]; do
    [ "$(pid)" = "$2" ] || return 2
    on_cameras && return 0
    sleep 0.2
  done
  return 1
}
relaunch() {
  adb shell am force-stop "$APP"
  adb shell am start -W -n "$APP/.MainActivity" > /dev/null
  for _ in $(seq 1 60); do on_cameras && return 0; sleep 0.5; done
  return 1
}
# One camera through Add camera → Other camera: HD and Standard links, a name.
add_camera() {
  local name=$1 path=$2 f
  for _ in $(seq 1 120); do nodes | grep -q '|Other camera|' && break; sleep 0.5; done
  tap_node '\|Other camera\|' || return 1
  sleep 2
  mapfile -t f < <(fields)
  # shellcheck disable=SC2086
  { adb shell input tap ${f[0]}; adb shell input text "rtsp://10.0.2.2:$RTSP/$path"; }
  # shellcheck disable=SC2086
  { adb shell input tap ${f[1]}; adb shell input text "rtsp://10.0.2.2:$RTSP/${path}_sub"; }
  adb shell input keyevent KEYCODE_ESCAPE
  sleep 1
  mapfile -t f < <(fields)
  # shellcheck disable=SC2086
  { adb shell input tap ${f[${#f[@]}-1]}; adb shell input text "$name"; }
  adb shell input keyevent KEYCODE_ESCAPE
  sleep 1
  tap_node '\|Add camera\|' || return 1
  for _ in $(seq 1 120); do nodes | grep -q 'is ready' && break; sleep 0.5; done
  tap_node '\|Done\|' || return 1
  sleep 3
  tap_node '\|Not now\|' > /dev/null 2>&1 || true
  sleep 1
}

case "${1:-}" in
  camera)
    mkdir -p "$CAM"
    if [ "${2:-}" = stop ]; then
      [ -f "$CAM/pids" ] && xargs -r kill < "$CAM/pids" 2>/dev/null
      rm -f "$CAM/pids"; echo "test cameras stopped"; exit 0
    fi
    printf 'logLevel: warn\nrtspAddress: :%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\napi: no\npaths:\n  all_others:\n' "$RTSP" > "$CAM/mediamtx.yml"
    (cd "$CAM" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$CAM/mediamtx.log" 2>&1 &
    echo $! > "$CAM/pids"
    sleep 4
    # Four patterns, keyframes as the E1 Pro: every 2 s on HD, 1 s on Standard.
    i=0
    for src in "testsrc2" "testsrc" "life=mold=10:ratio=0.1:death_color=#204060:life_color=#40c0a0" "smptehdbars"; do
      path=${NAMES[$i],,}
      move=""
      [ "$src" = smptehdbars ] && move=",hue=H=2*PI*t/8"
      # A source with options takes the size after a colon.
      sep="="
      [[ $src == *=* ]] && sep=":"
      ffmpeg -nostdin -loglevel error -re -f lavfi -i "$src${sep}size=960x540:rate=15" -vf "format=yuv420p$move" -c:v libx264 \
        -preset ultrafast -tune zerolatency -b:v 900k -g 30 -keyint_min 30 -sc_threshold 0 \
        -f rtsp "rtsp://127.0.0.1:$RTSP/$path" > "$CAM/ffmpeg-$path.log" 2>&1 &
      echo $! >> "$CAM/pids"
      ffmpeg -nostdin -loglevel error -re -f lavfi -i "$src${sep}size=640x360:rate=10" -vf "format=yuv420p$move" -c:v libx264 \
        -preset ultrafast -tune zerolatency -b:v 400k -g 10 -keyint_min 10 -sc_threshold 0 \
        -f rtsp "rtsp://127.0.0.1:$RTSP/${path}_sub" > "$CAM/ffmpeg-${path}_sub.log" 2>&1 &
      echo $! >> "$CAM/pids"
      i=$((i + 1))
    done
    sleep 4
    for n in "${NAMES[@]}"; do
      for s in "" _sub; do
        printf '%s%s: ' "${n,,}" "$s"
        ffprobe -v error -rtsp_transport tcp -show_entries stream=codec_name,width,height -of csv=p=0 \
          "rtsp://127.0.0.1:$RTSP/${n,,}$s"
      done
    done
    ;;
  emulator)
    mkdir -p "$AVD/$NAME.avd"
    printf 'avd.ini.encoding=UTF-8\npath=%s\ntarget=android-36\n' "$AVD/$NAME.avd" > "$AVD/$NAME.ini"
    cat > "$AVD/$NAME.avd/config.ini" <<EOF
AvdId=$NAME
avd.ini.displayname=$NAME
avd.ini.encoding=UTF-8
PlayStore.enabled=false
abi.type=x86_64
hw.cpu.arch=x86_64
hw.cpu.ncore=4
hw.ramSize=4096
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
    ANDROID_AVD_HOME=$AVD "$ANDROID_HOME/emulator/emulator" -avd "$NAME" -no-window -no-audio \
      -gpu swiftshader_indirect -port "$PORT" -no-snapshot -no-boot-anim > "$AVD/emulator.log" 2>&1 &
    for _ in $(seq 1 150); do
      [ "$(adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ] && break
      sleep 2
    done
    adb shell getprop ro.product.cpu.abilist
    ;;
  emulator-stop)
    adb emu kill
    ;;
  install)
    apk=${2:?apk}
    adb uninstall "$APP" > /dev/null 2>&1
    adb install "$apk"
    ;;
  setup)
    adb shell am start -W -n "$APP/.MainActivity" | grep TotalTime
    for _ in $(seq 1 60); do nodes | grep -q "Phone only" && break; sleep 0.5; done
    tap_node '\|Phone only\|' || exit 1
    i=0
    for n in "${NAMES[@]}"; do
      if [ $i -gt 0 ]; then
        for _ in $(seq 1 40); do on_cameras && break; sleep 0.5; done
        tap_node '\|Add camera\|' || exit 1
      fi
      add_camera "$n" "${n,,}" || { echo "FAIL: adding $n"; nodes | head -30; exit 1; }
      echo "added $n"
      i=$((i + 1))
    done
    for _ in $(seq 1 40); do on_cameras && break; sleep 0.5; done
    on_cameras && echo "setup: four cameras, the grid button shows" || { echo "FAIL: no grid button"; nodes | head -30; exit 1; }
    ;;
  journey)
    out=${2:?out dir}
    mkdir -p "$out"
    log=$out/journey.txt
    say() { echo "$*" | tee -a "$log"; }
    : > "$log"
    adb logcat -b all -c
    on_cameras || relaunch || { say "FAIL: not on the cameras list"; exit 1; }
    p=$(pid)
    sleep 3
    shot "$out/01_cameras.png"
    tap_node '\|Live grid\|' || exit 1
    ms=$(wait_live 30 "$p") && say "1. grid: 4 tiles live in $ms ms" || say "1. FAILED: $(live_tiles) of 4 live"
    sleep 4
    shot "$out/02_grid_live.png"
    tap_node '\|Porch, Live\|' || exit 1
    ms=$(wait_node 'Live · Standard' 30 "$p") && say "2. a tile: its live view in $ms ms" || say "2. FAILED: no live view"
    sleep 3
    shot "$out/03_tile_live_view.png"
    tap_node '\|Back\|' || adb shell input keyevent KEYCODE_BACK
    ms=$(wait_live 30 "$p") && say "3. back: 4 tiles live again in $ms ms" || say "3. FAILED: $(live_tiles) of 4 live after back"
    sleep 2
    shot "$out/04_grid_back.png"
    adb shell input keyevent KEYCODE_HOME
    sleep 5
    closed=$(adb logcat -d -s flutter | grep -c 'closed (paused)')
    say "4. background: $closed sessions closed (paused)"
    adb shell am start -n "$APP/.MainActivity" > /dev/null
    ms=$(wait_live 30 "$p") && say "5. foreground: 4 tiles live in $ms ms" || say "5. FAILED: $(live_tiles) of 4 live after foreground"
    sleep 2
    shot "$out/05_grid_foreground.png"
    tap_node '\|Pick cameras\|' || exit 1
    sleep 2
    shot "$out/06_picker.png"
    tap_node '\|Shed\|' && sleep 1 && tap_node '\|Done\|'
    sleep 3
    n=$(live_tiles)
    say "6. picker: Shed out, $n tiles live"
    shot "$out/07_grid_three.png"
    tap_node '\|Pick cameras\|' && sleep 2 && tap_node '\|Shed\|' && sleep 1 && tap_node '\|Done\|'
    ms=$(wait_live 30 "$p") && say "7. Shed back: 4 tiles live in $ms ms" || say "7. FAILED: $(live_tiles) of 4 live"
    adb shell input keyevent KEYCODE_BACK
    wait_cameras 15 "$p"
    [ "$(pid)" = "$p" ] && say "8. no crash (pid $p)" || say "8. FAILED: the app restarted"
    adb logcat -d -s flutter > "$out/journey_logcat.txt"
    ;;
  loop)
    out=${2:?out dir}; cycles=${3:-30}
    mkdir -p "$out"
    csv=$out/cycles.csv
    echo "cycle,result,live_ms,tile_ms,back_ms,background_ms" > "$csv"
    adb logcat -b all -c
    # The app's lines as they come: the ring buffer drops the first cycles.
    $ADB -s "$DEV" logcat -s flutter > "$out/logcat_flutter.txt" 2>&1 &
    logger=$!
    trap 'kill $logger 2>/dev/null' EXIT
    on_cameras || relaunch || { echo "FAIL: not on the cameras list"; exit 1; }
    opened0=$(hub_count 'session opened') gone0=$(hub_count 'viewer gone')
    crashes=0 stuck=0
    for i in $(seq 1 "$cycles"); do
      p=$(pid)
      live='' tile='' back='' bg='' result=ok
      tap_node '\|Live grid\|' || { relaunch; tap_node '\|Live grid\|'; }
      live=$(wait_live 30 "$p"); rc=$?
      [ $rc -eq 2 ] && result=crash
      [ $rc -eq 1 ] && result=not_live
      # Every fifth: a tile's live view and back.
      if [ "$result" = ok ] && [ $(( i % 5 )) -eq 0 ]; then
        name=${NAMES[$(( (i / 5) % 4 ))]}
        if tap_node "\|$name, Live\|"; then
          tile=$(wait_node 'Live · Standard' 30 "$p"); rc=$?
          [ $rc -eq 2 ] && result=crash
          [ $rc -eq 1 ] && result=no_tile_video
        else
          # That tile is connecting again (it froze): no tap.
          result=tile_not_live
        fi
        if [ "$result" = ok ]; then
          adb shell input keyevent KEYCODE_BACK
          back=$(wait_live 30 "$p"); rc=$?
          [ $rc -eq 2 ] && result=crash
          [ $rc -eq 1 ] && result=not_live_after_back
        fi
      fi
      # Every tenth: to the background and back.
      if [ "$result" = ok ] && [ $(( i % 10 )) -eq 0 ]; then
        adb shell input keyevent KEYCODE_HOME
        sleep 3
        adb shell am start -n "$APP/.MainActivity" > /dev/null
        bg=$(wait_live 30 "$p"); rc=$?
        [ $rc -eq 2 ] && result=crash
        [ $rc -eq 1 ] && result=not_live_after_foreground
      fi
      if [ "$result" != crash ]; then
        adb shell input keyevent KEYCODE_BACK
        if ! wait_cameras 15 "$p"; then
          [ "$(pid)" = "$p" ] && result=${result}_stuck || result=crash
        fi
        sleep 1
        [ "$(pid)" = "$p" ] || result=crash
      fi
      if [ "$result" = crash ]; then
        crashes=$((crashes + 1))
        { echo "== cycle $i (pid $p)"; crash_lines "$p"; } >> "$out/crashes.txt"
        adb logcat -d -b all > "$out/logcat_crash_$i.txt" 2>/dev/null
        relaunch || { echo "FAIL: the app didn't come back"; break; }
      elif [[ $result == *stuck* ]]; then
        stuck=$((stuck + 1)); relaunch
      fi
      echo "$i,$result,$live,$tile,$back,$bg" | tee -a "$csv"
    done
    fatal=$(adb logcat -d -b crash 2>/dev/null | grep -c 'Fatal signal\|FATAL EXCEPTION')
    sleep 2
    kill $logger 2>/dev/null
    adb shell run-as "$APP" cat files/phone-hub.log > "$out/phone-hub.log"
    opened=$(( $(grep -c 'session opened' "$out/phone-hub.log") - opened0 ))
    gone=$(( $(grep -c 'viewer gone' "$out/phone-hub.log") - gone0 ))
    errors=$(grep -cE ' ERROR |panicked' "$out/phone-hub.log")
    {
      echo "cycles $cycles, crashes $crashes, stuck $stuck, fatal lines in the crash log $fatal"
      echo "the phone hub: $opened sessions opened, $gone ended, $errors errors or panics"
    } | tee "$out/summary.txt"
    ;;
  frames)
    # Each live tile's session, when it closed: "tile N (id) closed (why): F frames in S s".
    out=${2:?out dir}
    f=$out/logcat_flutter.txt
    [ -f "$f" ] || adb logcat -d -s flutter > "$f"
    opened=$(grep -c '\[grid\] tile' "$f")
    [ "$opened" -gt 0 ] || { echo "no [grid] lines in $f"; exit 1; }
    total=$(grep -c 'closed (' "$f")
    zero=$(grep 'closed (' "$f" | grep -c ': 0 frames\|: ? frames')
    live=$(grep -c '\] tile .* live in' "$f")
    failed=$(grep -c '\] tile .* failed' "$f")
    frozen=$(grep -c 'froze;' "$f")
    echo "sessions live $live, closed $total, closed without frames $zero, failed $failed, froze $frozen" |
      tee "$out/frames.txt"
    grep 'closed (' "$f" | sed -E 's/.*: ([0-9]+) frames in ([0-9.]+) s/\1 \2/' |
      awk '{ n++; f += $1; s += $2; if (min == "" || $1 < min) min = $1 } END {
        if (n) printf "frames per session: min %d, mean %.0f; mean %.1f s, %.1f fps\n", min, f / n, s / n, f / s }' |
      tee -a "$out/frames.txt"
    ;;
  *)
    sed -n '2,21p' "$0"; exit 2 ;;
esac
