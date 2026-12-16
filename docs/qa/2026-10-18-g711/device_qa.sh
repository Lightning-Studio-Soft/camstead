#!/usr/bin/env bash
# G.711 sound on an Android emulator (ADR 0050), from the repo root in
# `nix develop` (README here), one step at a time:
#
#   device_qa.sh camera start|stop   mediamtx on :19464 with a test pattern: g711_sub (640x360 10 fps,
#                                     A-law 8 kHz), g711_main (1280x720 20 fps, µ-law 16 kHz); a 440 Hz
#                                     bed, a white frame and a 100 ms 1 kHz beep every 2 s
#   device_qa.sh native              the hub library the app embeds, x86_64 only (the emulator's)
#   device_qa.sh emulator            an API 36 x86_64 AVD of its own on emulator-5600, with sound but no
#                                     host audio: it plays into our own PulseAudio null sink (app/build/pulse-g711); gRPC on :8600
#   device_qa.sh journey <out>       under the emulator lock: integration_test/g711_test.dart (Phone
#                                     only: live view unmuted, an HD recording in the clip player, then
#                                     the hub files g711_qa.sh kept, served on :19470), while the
#                                     emulator's own sound output is recorded from that sink
#                                     (parec, real time); then what was heard in each span (heard.py) and
#                                     the decoders the phone used (dumpsys media.metrics)
#   device_qa.sh mac                 the same files through AVFoundation on the Mac and in an iOS
#                                     Simulator (MAC=user@host SIM=<booted udid>; avcheck.swift)
#   device_qa.sh stop                the emulator
#
# Test patterns only: never the test camera. The camera, AVD and the
# sound recorded live in app/build (gitignored) or private/.
set -uo pipefail
ROOT=$(git rev-parse --show-toplevel)
QA=$ROOT/docs/qa/2026-10-18-g711
CAM=$ROOT/app/build/cam-g711
AVD=$ROOT/app/build/avd-g711
NAME=camstead_g711_api36
DEV=${DEV:-emulator-5600}
GRPC=${GRPC:-8600}
RTSP=${RTSP:-19464}
FILES_PORT=${FILES_PORT:-19470}
# The hub files to play (`FILES=` plays none).
FILES=${FILES-porch_minute.mp4,porch_event.mp4,porch_export.mp4,yard_manual_main.mp4,yard_export.mp4}

adb_dev() { "$ANDROID_HOME/platform-tools/adb" -s "$DEV" "$@" < /dev/null; }

# Our own PulseAudio: a null sink, nothing else, on a socket in app/build.
PULSE=$ROOT/app/build/pulse-g711
pa_bin() { # PulseAudio's tools from nixpkgs (the folder)
  nix shell nixpkgs#pulseaudio -c sh -c 'dirname "$(command -v parec)"'
}
pa() { # a PulseAudio tool, talking only to our server (the binary itself, so `&` gets its pid)
  local tool=$1; shift
  PULSE_SERVER=unix:$PULSE/native PULSE_CLIENTCONFIG=$PULSE/client.conf XDG_RUNTIME_DIR=$PULSE HOME=$PULSE \
    "$PA_BIN/$tool" "$@"
}
pulse_start() {
  mkdir -p "$PULSE"
  PA_BIN=$(pa_bin)
  printf 'autospawn = no\n' > "$PULSE/client.conf"
  printf 'load-module module-native-protocol-unix socket=%s/native auth-anonymous=1\nload-module module-null-sink sink_name=g711 rate=48000 channels=2\nset-default-sink g711\n' \
    "$PULSE" > "$PULSE/default.pa"
  XDG_RUNTIME_DIR=$PULSE HOME=$PULSE PULSE_RUNTIME_PATH=$PULSE PULSE_STATE_PATH=$PULSE \
    "$PA_BIN/pulseaudio" -n -F "$PULSE/default.pa" --daemonize=no --exit-idle-time=-1 \
    --use-pid-file=no --system=no --log-target=file:"$PULSE/pulse.log" > /dev/null 2>&1 &
  echo $! > "$PULSE/pid"
  for _ in $(seq 1 30); do
    pa pactl info 2> /dev/null | grep -q 'Default Sink: g711' && { echo "sound server: our own, default sink g711 (null)"; return 0; }
    sleep 1
  done
  echo "FAILED: our sound server didn't start ($PULSE/pulse.log)"; return 1
}

camera_start() {
  mkdir -p "$CAM"
  printf 'logLevel: warn\nrtspAddress: :%s\nrtpAddress: :%s\nrtcpAddress: :%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\napi: no\nmoq: no\npaths:\n  all_others:\n' \
    "$RTSP" $((RTSP + 2)) $((RTSP + 3)) > "$CAM/mediamtx.yml"
  (cd "$CAM" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$CAM/mediamtx.log" 2>&1 &
  echo $! > "$CAM/pids"
  sleep 4
  publish() { # path size fps kbps gop audio-codec audio-rate
    local graph="testsrc2=size=$2:rate=$3,drawbox=x=0:y=0:w=iw:h=ih:color=white:t=fill:enable=lt(mod(t\,2)\,0.1)[out0];aevalsrc=exprs=if(lt(mod(t\,2)\,0.1)\,0.5*sin(2*PI*1000*t)\,0.05*sin(2*PI*440*t)):s=$7:c=mono:n=$(($7 / 50))[out1]"
    ffmpeg -nostdin -loglevel error -re -f lavfi -i "$graph" -c:v libx264 -preset ultrafast -tune zerolatency \
      -b:v "$4k" -maxrate "$4k" -bufsize "$((2 * $4))k" -g "$5" -keyint_min "$5" -sc_threshold 0 -pix_fmt yuv420p \
      -c:a "$6" -ar "$7" -ac 1 -f rtsp "rtsp://127.0.0.1:$RTSP/$1" > "$CAM/ffmpeg-$1.log" 2>&1 &
    echo $! >> "$CAM/pids"
  }
  publish g711_main 1280x720 20 2000 40 pcm_mulaw 16000
  publish g711_sub 640x360 10 400 10 pcm_alaw 8000
  # The same with AAC-LC at 16 kHz (the E1 Pro's sound), to compare.
  publish aac_main 1280x720 20 2000 40 aac 16000
  publish aac_sub 640x360 10 400 10 aac 16000
  sleep 3
  for p in g711_main g711_sub aac_main aac_sub; do
    printf '%s: ' "$p"
    ffprobe -v error -rtsp_transport tcp -show_entries stream=codec_name,sample_rate,width,height -of csv=p=0 \
      "rtsp://127.0.0.1:$RTSP/$p" | tr '\n' ' '
    echo
  done
}

case "${1:-}" in
  camera)
    if [ "${2:-}" = stop ]; then
      [ -f "$CAM/pids" ] && xargs -r kill < "$CAM/pids" 2> /dev/null
      rm -f "$CAM/pids"; echo "test camera stopped"; exit 0
    fi
    camera_start
    ;;
  native)
    : "${ANDROID_HOME:?run inside nix develop}"
    export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$ANDROID_HOME/ndk/28.2.13676358}"
    out=$ROOT/app/packages/camstead_hub_native/native/android-x64
    (cd "$ROOT/hub" && cargo ndk -t x86_64 --platform 26 build --profile embed -p camstead-embed) || exit 1
    mkdir -p "$out"
    cp "$ROOT/hub/target/x86_64-linux-android/embed/libcamstead_embed.so" "$out/"
    ls -l "$out"
    ;;
  emulator)
    : "${ANDROID_HOME:?run inside nix develop}"
    mkdir -p "$AVD/$NAME.avd"
    printf 'avd.ini.encoding=UTF-8\npath=%s\ntarget=android-36\n' "$AVD/$NAME.avd" > "$AVD/$NAME.ini"
    cat > "$AVD/$NAME.avd/config.ini" << EOF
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
hw.audioOutput=yes
hw.audioInput=no
image.sysdir.1=system-images/android-36/google_apis/x86_64/
tag.display=Google APIs
tag.id=google_apis
EOF
    # Sound, but never out of this machine's speakers: the emulator plays
    # into a PulseAudio server of our own whose only sink is a null one
    # (its socket, runtime folder and client config ours, no autospawn),
    # and the journey records that sink's monitor in real time.
    pulse_start || exit 1
    # The emulator loads libpulse by name (NixOS has it only in the store),
    # and only its windowed qemu has PulseAudio (-no-window's headless one
    # can't): a hidden Qt window on Qt's offscreen platform, no display.
    QT_QPA_PLATFORM=offscreen PULSE_SERVER=unix:$PULSE/native PULSE_CLIENTCONFIG=$PULSE/client.conf \
      XDG_RUNTIME_DIR=$PULSE LD_LIBRARY_PATH="$(dirname "$PA_BIN")/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
      ANDROID_AVD_HOME=$AVD "$ANDROID_HOME/emulator/emulator" -avd "$NAME" -qt-hide-window \
      -audio pa -grpc "$GRPC" -gpu swiftshader_indirect -port "${DEV#emulator-}" -no-snapshot -no-boot-anim \
      > "$AVD/emulator.log" 2>&1 &
    echo $! > "$AVD/pid"
    for _ in $(seq 1 150); do
      [ "$(adb_dev shell getprop sys.boot_completed 2> /dev/null | tr -d '\r')" = 1 ] && break
      sleep 2
    done
    echo "$DEV: Android $(adb_dev shell getprop ro.build.version.release | tr -d '\r'), $(adb_dev shell getprop ro.product.cpu.abilist | tr -d '\r')"
    "$0" volume
    ;;
  sound)
    # Who plays into our sound server.
    PA_BIN=$(pa_bin)
    pa pactl list short clients; pa pactl list short sink-inputs; pa pactl list short sinks
    ;;
  volume)
    # Media at full volume, so what's heard isn't near the floor.
    adb_dev shell cmd media_session volume --stream 3 --set 15 2>&1 | tail -2
    adb_dev shell cmd audio set-volume 3 15 2>&1 | tail -2
    adb_dev shell cmd media_session volume --stream 3 --get 2>&1 | tail -1
    ;;
  journey)
    out=${2:?out dir}; shift 2
    mkdir -p "$out" "$QA/private/device"; out=$(cd "$out" && pwd)
    priv=$QA/private/device
    "$0" volume > /dev/null
    # The hub's files, as g711_qa.sh kept them.
    (cd "$QA/private/files" && exec python3 -I -m http.server "$FILES_PORT" --bind 127.0.0.1) > "$priv/files.log" 2>&1 &
    server=$!
    # What the phone plays: the null sink's monitor, 16 kHz mono, from now.
    PA_BIN=$(pa_bin)
    pa pactl info | grep -q 'Default Sink: g711' || { echo "FAILED: our sound server isn't up (device_qa.sh emulator)"; exit 1; }
    date +%s%6N > "$priv/audio.raw.start"
    PULSE_SERVER=unix:$PULSE/native PULSE_CLIENTCONFIG=$PULSE/client.conf XDG_RUNTIME_DIR=$PULSE HOME=$PULSE \
      "$PA_BIN/parec" -d g711.monitor --rate=16000 --channels=1 --format=s16le --latency-msec=20 \
      > "$priv/audio.raw" 2> "$priv/parec.log" &
    grpc=$!
    sleep 2
    adb_dev logcat -c
    (cd "$ROOT/app" && tool/lock.sh emulator tool/capture_shots.sh "$DEV" "$out" integration_test/g711_test.dart \
      --dart-define=FILES="$FILES" --dart-define=FILES_URL="http://10.0.2.2:$FILES_PORT" "$@")
    sleep 1
    kill "$grpc" "$server" 2> /dev/null
    adb_dev logcat -d > "$priv/logcat.txt"
    # The decoders it used (MediaCodec's own records).
    adb_dev shell dumpsys media.metrics 2> /dev/null > "$priv/metrics.txt"
    grep -o -E 'android\.media\.mediacodec\.(codec|mime)=[^,]*' "$priv/metrics.txt" | paste - - | sort | uniq -c > "$out/decoders.txt"
    grep -o -E 'Created component \[[^]]*\]' "$priv/logcat.txt" | sort | uniq -c >> "$out/decoders.txt"
    cat "$out/decoders.txt"
    python3 -I "$QA/heard.py" "$priv/audio.raw" "$out/results.txt" | tee "$out/heard.txt"
    ;;
  mac)
    # The hub's files (g711_qa.sh) through AVFoundation on the Mac and in a
    # booted iOS Simulator (avcheck.swift): MAC=user@host SIM=<udid>.
    mac=${MAC:?MAC=user@host}; sim=${SIM:?SIM=a booted simulator}
    dir=/tmp/camstead-g711-check
    names=$(cd "$QA/private/files" && ls -- *.mp4 | tr '\n' ' ')
    ssh -o BatchMode=yes "$mac" "rm -rf $dir && mkdir -p $dir" || exit 1
    (cd "$QA/private/files" && scp -q -o BatchMode=yes -- *.mp4 "$QA/avcheck.swift" "$mac:$dir/") || exit 1
    ssh -o BatchMode=yes "$mac" "cd $dir && swiftc -O -o avcheck avcheck.swift &&
      xcrun -sdk iphonesimulator swiftc -O -target arm64-apple-ios17.0-simulator avcheck.swift -o avcheck-sim &&
      echo \"## macOS \$(sw_vers -productVersion)\" && ./avcheck $names &&
      echo '## iOS Simulator $sim' && for f in $names; do xcrun simctl spawn $sim $dir/avcheck-sim $dir/\$f; done"
    ;;
  stop)
    [ -f "$AVD/pid" ] && kill "$(cat "$AVD/pid")" 2> /dev/null
    [ -f "$PULSE/pid" ] && kill "$(cat "$PULSE/pid")" 2> /dev/null
    rm -f "$AVD/pid" "$PULSE/pid"; echo "emulator and its sound server stopped"
    ;;
  *)
    sed -n '2,24p' "$0"; exit 2 ;;
esac
