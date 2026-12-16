#!/usr/bin/env bash
# Phone only when the phone's network goes and comes back (ADR 0048, README
# here): how long from the network back to "Connecting" on the camera's
# tile, to the camera online, and to live video. From the repo root, in
# `nix develop`, one step at a time:
#
#   network_qa.sh camera start|stop     test pattern on :18557 (garden, garden_sub)
#   network_qa.sh emulator [stop]       an API 36 x86_64 AVD on emulator-5596
#   network_qa.sh install <apk>         a fresh install
#   network_qa.sh setup                 Phone only, then the test camera
#   network_qa.sh away on|off           mobile data can't reach the camera
#                                       (iptables on the emulator's cellular
#                                       link, as away from home; adb root)
#   network_qa.sh cycle <out> airplane|wifi <runs> [hold s]
#                                       cut the network (airplane mode, or
#                                       Wi-Fi off with mobile data on), wait
#                                       until the tile is down, hold, bring
#                                       it back, time it; cycles.csv in <out>
#   network_qa.sh shot <out> <file>     a screenshot of the emulator
#   network_qa.sh shots <out>           the README's screenshots (after away on)
#   network_qa.sh hubtimes <device ms>  the hub's status lines since then
#
# Times are measured twice: what the screen shows (uiautomator, polled, so
# within about a second) and what the hub inside the app logged (its
# `camera status` lines in files/phone-hub.log, read with run-as, against
# the emulator's clock when the network came back). Live video is "Live ·
# Standard" in the camera's view, opened as soon as the tile is online.
# Run the cycles under `app/tool/lock.sh emulator`. DEV picks the device.
set -uo pipefail
ROOT=$(git rev-parse --show-toplevel)
DEV=${DEV:-emulator-5596}
APP=com.mycamstead.app
WORK=$ROOT/app/build/network-qa
AVD=$WORK/avd
NAME=camstead_net_api36
RTSP=18557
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
dev_ms() { adb shell date +%s%3N | tr -d '\r'; }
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
fields() {
  adb shell uiautomator dump /sdcard/ui.xml > /dev/null 2>&1
  adb shell cat /sdcard/ui.xml | tr '>' '\n' | grep -o '<node [^>]*class="android.widget.EditText"[^>]*' |
    sed -E 's/.*bounds="\[([0-9]+),([0-9]+)\]\[([0-9]+),([0-9]+)\]".*/\1 \2 \3 \4/' |
    while read -r x1 y1 x2 y2; do echo "$(( (x1 + x2) / 2 )) $(( (y1 + y2) / 2 ))"; done
}
# The Garden tile's label: "Garden" when online, "Garden, Offline" and so on.
tile() { nodes | grep -oE '\|Garden(, [^|]*)?\|' | head -1 | tr -d '|'; }
# Waits up to $2 s for the tile to match $1; prints the wait in ms.
wait_tile() {
  local start=$(now_ms) limit=$(( $2 * 1000 )) t
  while [ $(( $(now_ms) - start )) -lt "$limit" ]; do
    t=$(tile)
    [[ $t =~ $1 ]] && { echo $(( $(now_ms) - start )); return 0; }
    sleep 0.2
  done
  return 1
}
# The hub's camera status lines since the device time $1 (ms): ms after $1 and status.
hub_status_since() {
  adb shell run-as "$APP" cat files/phone-hub.log 2>/dev/null | tr -d '\r' |
    grep -E 'camera status|network changed|rtsp: (trying again now|streaming)|streaming' |
    while read -r line; do
      ts=${line%% *}
      ms=$(date -d "$ts" +%s%3N 2>/dev/null) || continue
      [ "$ms" -ge "$1" ] && echo "$(( ms - $1 )) ${line#* }"
    done
}
net_down() {
  case $1 in
    airplane) adb shell cmd connectivity airplane-mode enable ;;
    wifi) adb shell svc wifi disable ;;
  esac
}
net_back() {
  case $1 in
    airplane) adb shell cmd connectivity airplane-mode disable ;;
    wifi) adb shell svc wifi enable ;;
  esac
}

case "${1:-}" in
  camera)
    mkdir -p "$WORK/cam"
    if [ "${2:-}" = stop ]; then
      [ -f "$WORK/cam/pids" ] && xargs -r kill < "$WORK/cam/pids" 2>/dev/null
      rm -f "$WORK/cam/pids"; echo "test camera stopped"; exit 0
    fi
    printf 'logLevel: warn\nrtspAddress: :%s\nrtpAddress: :18658\nrtcpAddress: :18659\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\napi: no\npaths:\n  all_others:\n' "$RTSP" > "$WORK/cam/mediamtx.yml"
    (cd "$WORK/cam" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$WORK/cam/mediamtx.log" 2>&1 &
    echo $! > "$WORK/cam/pids"
    sleep 4
    # Keyframes as the E1 Pro: every 2 s on main, every 1 s on sub.
    ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=1280x720:rate=20" -c:v libx264 \
      -preset ultrafast -tune zerolatency -b:v 1500k -g 40 -keyint_min 40 -sc_threshold 0 \
      -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$RTSP/garden" > "$WORK/cam/ffmpeg-main.log" 2>&1 &
    echo $! >> "$WORK/cam/pids"
    ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=640x360:rate=10" -c:v libx264 \
      -preset ultrafast -tune zerolatency -b:v 400k -g 10 -keyint_min 10 -sc_threshold 0 \
      -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$RTSP/garden_sub" > "$WORK/cam/ffmpeg-sub.log" 2>&1 &
    echo $! >> "$WORK/cam/pids"
    sleep 3
    for p in garden garden_sub; do
      ffprobe -v error -rtsp_transport tcp -show_entries stream=codec_name,width,height -of csv=p=0 \
        "rtsp://127.0.0.1:$RTSP/$p"
    done
    ;;
  emulator)
    if [ "${2:-}" = stop ]; then adb emu kill; exit 0; fi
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
    ANDROID_AVD_HOME=$AVD "$ANDROID_HOME/emulator/emulator" -avd "$NAME" -no-window -no-audio \
      -gpu swiftshader_indirect -port 5596 -no-snapshot -no-boot-anim > "$AVD/emulator.log" 2>&1 &
    for _ in $(seq 1 150); do
      [ "$(adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ] && break
      sleep 2
    done
    adb shell getprop ro.product.cpu.abilist
    adb shell ip -br addr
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
    for _ in $(seq 1 120); do nodes | grep -q '|Other camera|' && break; sleep 0.5; done
    tap_node '\|Other camera\|' || exit 1
    sleep 2
    mapfile -t f < <(fields)
    echo "fields: ${#f[@]} (${f[*]})"
    # Main link, Standard link, username, password, name.
    # shellcheck disable=SC2086
    { adb shell input tap ${f[0]}; sleep 1; adb shell input text "rtsp://10.0.2.2:$RTSP/garden"; sleep 1; }
    # shellcheck disable=SC2086
    { adb shell input tap ${f[1]}; sleep 1; adb shell input text "rtsp://10.0.2.2:$RTSP/garden_sub"; sleep 1; }
    adb shell input keyevent KEYCODE_ESCAPE
    sleep 1
    mapfile -t f < <(fields)
    # shellcheck disable=SC2086
    { adb shell input tap ${f[${#f[@]}-1]}; adb shell input text "Garden"; }
    adb shell input keyevent KEYCODE_ESCAPE
    sleep 1
    tap_node '\|Add camera\|' || exit 1
    for _ in $(seq 1 120); do nodes | grep -q 'is ready' && break; sleep 0.5; done
    tap_node '\|Done\|' || adb shell input tap 539 1467
    sleep 4
    tap_node '\|Not now\|' || true
    sleep 2
    nodes | grep -q 'Garden' && echo "setup: on the cameras list" || { echo "FAIL: no Garden"; nodes | head -20; exit 1; }
    ;;
  away)
    # The emulator's cellular link reaches the host like its Wi-Fi does;
    # away from home it can't reach the camera. Dropped, not refused: a
    # connection out that way waits for its timeout, as on a real phone.
    adb root > /dev/null; sleep 2
    cell=$(adb shell ip -o -4 addr | awk '$2 !~ /^(lo|wlan)/ {print $2; exit}' | tr -d '\r')
    echo "cellular link: $cell"
    if [ "${2:-}" = on ]; then
      adb shell iptables -I OUTPUT -o "$cell" -p tcp --dport "$RTSP" -j DROP
    else
      adb shell iptables -D OUTPUT -o "$cell" -p tcp --dport "$RTSP" -j DROP
    fi
    adb shell iptables -S OUTPUT | grep "$RTSP" || echo "no rule"
    ;;
  cycle)
    out=${2:?out dir}; mode=${3:?airplane|wifi}; runs=${4:-3}; hold=${5:-30}
    mkdir -p "$out"
    csv=$out/cycles.csv
    [ -f "$csv" ] || echo "run,mode,down_ms,ui_connecting_ms,ui_online_ms,live_ms,hub_connecting_ms,hub_online_ms,hub_told_ms" > "$csv"
    for i in $(seq 1 "$runs"); do
      wait_tile '^Garden$' 90 > /dev/null || { echo "FAIL: Garden isn't online: $(tile)"; exit 1; }
      sleep 3
      c0=$(now_ms)
      net_down "$mode"
      down=$(wait_tile '^Garden, (Offline|Out of reach)' 90) || { echo "FAIL: never down: $(tile)"; exit 1; }
      echo "run $i: down after $(( $(now_ms) - c0 )) ms ($(tile))"
      sleep "$hold"
      [ "$i" = 1 ] && adb exec-out screencap -p > "$out/away_$mode.png"
      d0=$(dev_ms)
      t0=$(now_ms)
      net_back "$mode"
      conn='' online=''
      while [ $(( $(now_ms) - t0 )) -lt 90000 ]; do
        t=$(tile)
        [ -z "$conn" ] && [[ $t == 'Garden, Connecting' ]] && conn=$(( $(now_ms) - t0 ))
        [[ $t == 'Garden' ]] && { online=$(( $(now_ms) - t0 )); break; }
        sleep 0.2
      done
      live=''
      if [ -n "$online" ]; then
        tap_node '\|Garden\||^Garden\|'
        while [ $(( $(now_ms) - t0 )) -lt 120000 ]; do
          nodes | grep -qE 'Live · (Standard|HD)' && { live=$(( $(now_ms) - t0 )); break; }
          sleep 0.2
        done
        adb shell input keyevent KEYCODE_BACK
      fi
      lines=$(hub_status_since "$d0")
      echo "$lines" > "$out/hub_${mode}_$i.txt"
      hc=$(echo "$lines" | grep -m1 'status=Connecting' | cut -d' ' -f1)
      ho=$(echo "$lines" | grep -m1 'status=Online' | cut -d' ' -f1)
      ht=$(echo "$lines" | grep -m1 'network changed' | cut -d' ' -f1)
      echo "$i,$mode,$down,$conn,$online,$live,$hc,$ho,$ht" | tee -a "$csv"
      sleep 3
    done
    ;;
  shot)
    adb exec-out screencap -p > "${2:?out}/${3:?file}"
    ;;
  hubtimes)
    # The hub's lines since a device time in ms (what cycle reads).
    hub_status_since "${2:?device ms}"
    ;;
  shots)
    # The README's screenshots, with `away on`: online; away on mobile
    # data; the sheet; back on Wi-Fi while the camera is tried again (held
    # "connecting" by dropping its port on Wi-Fi too for a moment); live
    # view left open across a cut, then by itself back.
    out=${2:?out dir}; mkdir -p "$out"
    shoot() { adb exec-out screencap -p > "$out/$1"; echo "$1"; }
    wifi=$(adb shell ip -o -4 addr | awk '$2 ~ /^wlan/ {print $2; exit}' | tr -d '\r')
    wait_tile '^Garden$' 90 > /dev/null || { echo "FAIL: not online: $(tile)"; exit 1; }
    sleep 2; shoot 01_online.png
    adb shell svc wifi disable
    wait_tile '^Garden, Out of reach' 60 > /dev/null || { echo "FAIL: $(tile)"; exit 1; }
    sleep 2; shoot 02_away_mobile.png
    tap_node 'Watch from anywhere' || exit 1
    sleep 2; shoot 03_away_sheet.png
    adb shell input keyevent KEYCODE_BACK; sleep 1
    adb shell iptables -I OUTPUT -o "$wifi" -p tcp --dport "$RTSP" -j DROP
    adb shell svc wifi enable
    wait_tile '^Garden, Connecting' 30 > /dev/null || { echo "FAIL: $(tile)"; exit 1; }
    shoot 04_back_connecting.png
    adb shell iptables -D OUTPUT -o "$wifi" -p tcp --dport "$RTSP" -j DROP
    wait_tile '^Garden$' 60 > /dev/null || { echo "FAIL: $(tile)"; exit 1; }
    sleep 2; shoot 05_back_online.png
    tap_node '\|Garden\||^Garden\|'
    for _ in $(seq 1 60); do nodes | grep -qE 'Live · ' && break; sleep 0.5; done
    sleep 1; shoot 06_live.png
    adb shell svc wifi disable
    for _ in $(seq 1 120); do nodes | grep -qE 'Out of reach|\|Retry\|' && break; sleep 0.5; done
    sleep 1; shoot 07_live_away.png
    t0=$(now_ms)
    adb shell svc wifi enable
    for _ in $(seq 1 120); do nodes | grep -qE 'Live · ' && break; sleep 0.5; done
    echo "live view back by itself after $(( $(now_ms) - t0 )) ms"
    sleep 1; shoot 08_live_back.png
    adb shell input keyevent KEYCODE_BACK
    ;;
  *)
    sed -n '2,28p' "$0"; exit 2 ;;
esac
