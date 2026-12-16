#!/usr/bin/env bash
# H.265 cameras (ADR 0049): a test-pattern camera that sends H.265, the
# fixtures the hub's tests read, and the phone runs. From the repo root, in
# `nix develop` (README here), one step at a time:
#
#   h265_qa.sh camera start|stop      mediamtx on :18575 with ffmpeg test patterns:
#                                      h265 (1280x720, 20 fps, keyframe every 2 s, AAC beeps),
#                                      h264_sub (640x360, 10 fps, every 1 s), h265_sub (same, H.265)
#   h265_qa.sh fixture                 records hub/crates/camstead-media/tests/fixtures/h265_testsrc.rtp
#   h265_qa.sh hub <out>               a fresh hub with both test cameras: live, clips, 24/7, an export,
#                                      a time lapse, checked with ffprobe (no phone)
#   h265_qa.sh emulator                an API 36 x86_64 AVD of its own, booted on emulator-5598
#   h265_qa.sh codecs                  the emulator's HEVC decoders (MediaCodec)
#   h265_qa.sh journey <out> [args]    the Phone only journey on the emulator (integration_test/h265_test.dart)
#
# Test patterns only: never the test camera. Nothing but this script and
# the README is committed; the camera, AVD and runs live in app/build
# (gitignored) or in the <out> folder.
set -uo pipefail
ROOT=$(git rev-parse --show-toplevel)
CAM=$ROOT/app/build/cam-h265
AVD=$ROOT/app/build/avd-h265
NAME=camstead_h265_api36
DEV=${DEV:-emulator-5598}
RTSP=${RTSP:-18575}

camera_start() {
  mkdir -p "$CAM"
  printf 'logLevel: warn\nrtspAddress: :%s\nrtpAddress: :18976\nrtcpAddress: :18977\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\napi: no\nmoq: no\npaths:\n  all_others:\n' "$RTSP" > "$CAM/mediamtx.yml"
  (cd "$CAM" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$CAM/mediamtx.log" 2>&1 &
  echo $! > "$CAM/pids"
  sleep 4
  # HD: H.265 Main, a keyframe (IDR) every 2 s, no B-frames, and a beep a
  # second in AAC-LC at 16 kHz mono (as the E1 Pro's sound).
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=1280x720:rate=20" \
    -f lavfi -i "sine=frequency=880:sample_rate=16000:beep_factor=4" \
    -c:v libx265 -preset ultrafast -tune zerolatency -b:v 1200k -pix_fmt yuv420p \
    -x265-params "keyint=40:min-keyint=40:scenecut=0:open-gop=0:bframes=0:repeat-headers=1:log-level=error" \
    -c:a aac -b:a 32k -ac 1 -f rtsp "rtsp://127.0.0.1:$RTSP/h265" > "$CAM/ffmpeg-h265.log" 2>&1 &
  echo $! >> "$CAM/pids"
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=640x360:rate=10" -c:v libx264 \
    -preset ultrafast -tune zerolatency -b:v 400k -g 10 -keyint_min 10 -sc_threshold 0 \
    -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$RTSP/h264_sub" > "$CAM/ffmpeg-h264-sub.log" 2>&1 &
  echo $! >> "$CAM/pids"
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=640x360:rate=10" \
    -c:v libx265 -preset ultrafast -tune zerolatency -b:v 300k -pix_fmt yuv420p \
    -x265-params "keyint=10:min-keyint=10:scenecut=0:open-gop=0:bframes=0:repeat-headers=1:log-level=error" \
    -f rtsp "rtsp://127.0.0.1:$RTSP/h265_sub" > "$CAM/ffmpeg-h265-sub.log" 2>&1 &
  echo $! >> "$CAM/pids"
  # The fixture's stream: small, a keyframe every second.
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=320x180:rate=10" \
    -c:v libx265 -preset ultrafast -tune zerolatency -b:v 120k -pix_fmt yuv420p \
    -x265-params "keyint=10:min-keyint=10:scenecut=0:open-gop=0:bframes=0:repeat-headers=1:log-level=error" \
    -f rtsp "rtsp://127.0.0.1:$RTSP/fixture" > "$CAM/ffmpeg-fixture.log" 2>&1 &
  echo $! >> "$CAM/pids"
  sleep 4
  for p in h265 h264_sub h265_sub fixture; do
    printf '%s: ' "$p"
    ffprobe -v error -rtsp_transport tcp -show_entries stream=codec_name,codec_tag_string,width,height,r_frame_rate \
      -of csv=p=0 "rtsp://127.0.0.1:$RTSP/$p" | tr '\n' ' '
    echo
  done
}

# One file, as ffprobe and ffmpeg see it: codec, tag, size, frames, length,
# sound, decode errors.
file_info() { # label file
  local v a e
  v=$(ffprobe -v error -count_frames -select_streams v:0 \
    -show_entries stream=codec_name,codec_tag_string,profile,width,height,nb_read_frames -show_entries format=duration \
    -of default=nw=1:nk=1 "$2" | tr '\n' ' ')
  a=$(ffprobe -v error -select_streams a:0 -show_entries stream=codec_name,sample_rate -of default=nw=1:nk=1 "$2" | tr '\n' ' ')
  e=$(ffmpeg -nostdin -v error -i "$2" -f null - 2>&1 | wc -l)
  say "$1 | video (codec tag profile w h frames, seconds): ${v:-none} | sound: ${a:-none} | decode errors: $e"
}

hub_run() { # out: a fresh hub with both test cameras, no phone
  OUT=$1
  QA=$ROOT/docs/qa/2026-10-18-h265
  PRIV=$QA/private/hub
  rm -rf "$PRIV"; mkdir -p "$PRIV/hub" "$OUT"
  OUT=$(cd "$OUT" && pwd)
  PORT=19243 UDP=19253 DEV=19283
  # shellcheck source=../2026-10-17-hub-recording/lib.sh
  . "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
  trap 'for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done' EXIT
  : > "$OUT/qa.txt"
  (cd "$ROOT/hub" && cargo build -q -p camstead-hub --example live_probe) || exit 1
  start_hub
  say "the hub: $(git -C "$ROOT" log -1 --format='%h') + this change; camera: mediamtx :$RTSP (h265_qa.sh camera start)"
  add() { # name main sub
    hub POST /v1/cameras "{\"brand\":\"rtsp\",\"host\":\"\",\"username\":\"qa\",\"password\":\"test-pattern\",\"name\":\"$1\",\"mainUrl\":\"rtsp://127.0.0.1:$RTSP/$2\",\"subUrl\":\"rtsp://127.0.0.1:$RTSP/$3\"}" | jq -r .id
  }
  garden=$(add Garden h265 h264_sub)
  drive=$(add Drive h265 h265_sub)
  for c in "$garden" "$drive"; do cam=$c; wait_online; done
  sleep 3
  codecs() { hub GET "/v1/cameras/$1" | jq -c '[.streams[] | {id, codec, width, height}]'; }
  say "Garden (H.265 main, H.264 sub): $(codecs "$garden")"
  say "Drive (H.265 on both): $(codecs "$drive")"

  say ""
  say "### Live view through a headless viewer (str0m, the phone's part)"
  probe() { # label camera stream offers seconds
    local f=$PRIV/live_$1.annexb
    say "$1: $("$ROOT/hub/target/debug/examples/live_probe" "$API" "$owner" "$2" "$3" "$5" "$4" "$f" 2>&1 | tr '\n' ' ')"
    if [ -s "$f" ]; then
      local c
      c=$(ffprobe -v error -count_frames -select_streams v:0 -show_entries stream=codec_name,width,height,nb_read_frames \
        -of default=nw=1:nk=1 "$f" | tr '\n' ' ')
      say "  ffprobe of what arrived: $c; decode errors $(ffmpeg -nostdin -v error -i "$f" -f null - 2>&1 | wc -l)"
    fi
  }
  probe hd_with_h265 "$garden" main both 10
  probe hd_without_h265 "$garden" main h264 10
  probe sd_with_h265 "$garden" sub both 6
  probe h265_only_without_h265 "$drive" sub h264 3
  probe h265_only_with_h265 "$drive" sub both 6
  say "Garden after HD connected: $(codecs "$garden")"

  say ""
  say "### Recordings"
  fetch() { curl -ksS "$API$1" -H "Authorization: Bearer $owner" -o "$2"; }
  # An event clip on Drive (its sub stream is H.265).
  curl -sS -X POST "http://127.0.0.1:$DEV/dev/cameras/$drive/simulate/person?seconds=4" > /dev/null
  # A manual recording on Garden's HD (H.265 with its AAC beeps).
  manual=$(hub POST "/v1/cameras/$garden/recording" '{"stream":"main"}' | jq -r .clip.id)
  sleep 14
  hub DELETE "/v1/cameras/$garden/recording/$manual" > /dev/null
  sleep 6
  event=$(hub GET "/v1/clips?cameraId=$drive&limit=5" | jq -r '[.clips[] | select(.manual == false)][0].id')
  for pair in "event_clip_drive_sub:$event" "manual_garden_hd:$manual"; do
    name=${pair%%:*} id=${pair#*:}
    fetch "/v1/clips/$id" "$PRIV/$name.mp4"
    say "$name: $(hub GET "/v1/clips/$id/meta" | jq -c '{durationMs, sizeBytes, stream, manual}')"
    file_info "  $name" "$PRIV/$name.mp4"
  done

  # 24/7 on Garden's HD for 2 minutes and a bit, then an export of it.
  cam=$garden
  a0=$(ms)
  plan continuous main 1 > /dev/null
  say "24/7 on Garden's HD from $(iso "$a0")"
  sleep "${SECS:-135}"
  a1=$(ms)
  plan events sub 1 > /dev/null
  sleep 4
  segments "$a0" "$a1"
  n=0
  while IFS=$'\t' read -r id start dur size rec; do
    [ "$rec" = true ] && continue
    n=$((n + 1))
    fetch "/v1/clips/$id" "$PRIV/minute.mp4"
    file_info "  minute $n ($dur ms)" "$PRIV/minute.mp4"
  done < "$PRIV/segments.tsv"
  r=$(hub POST "/v1/cameras/$garden/exports" "{\"from\":\"$(iso "$a0")\",\"to\":\"$(iso "$a1")\"}")
  xid=$(jq -r .id <<< "$r")
  for _ in $(seq 1 300); do
    st=$(hub GET "/v1/exports/$xid")
    [ "$(jq -r .state <<< "$st")" != preparing ] && break
    sleep 0.2
  done
  say "export: $(jq -c '{state, durationMs, sizeBytes, segments, audio}' <<< "$st")"
  fetch "/v1/exports/$xid/video" "$PRIV/export.mp4"
  file_info "  export" "$PRIV/export.mp4"

  # A time lapse of Drive's H.265 sub: one keyframe a second for a minute.
  hub PUT "/v1/cameras/$drive/timelapse" '{"intervalSeconds":1,"spanMinutes":1,"fps":30,"stream":"sub","daily":null}' > /dev/null
  lapse=$(hub POST "/v1/cameras/$drive/timelapse/start" | jq -r .running.clipId)
  for _ in $(seq 1 120); do
    [ "$(hub GET "/v1/cameras/$drive/timelapse" | jq -r .running)" = null ] && break
    sleep 1
  done
  fetch "/v1/clips/$lapse" "$PRIV/timelapse.mp4"
  say "time lapse: $(hub GET "/v1/clips/$lapse/meta" | jq -c '{durationMs, sizeBytes, timelapse}')"
  file_info "  time lapse" "$PRIV/timelapse.mp4"

  sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -E "stream codec|serving another|codec|streaming|clip done|recording clip|time lapse" > "$OUT/hub_codecs.log"
  say ""
  say "hub log lines with errors: $(sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -c ' ERROR ')"
}

adb_dev() { "$ANDROID_HOME/platform-tools/adb" -s "$DEV" "$@" < /dev/null; }

case "${1:-}" in
  hub)
    hub_run "${2:?out dir}"
    ;;
  emulator)
    : "${ANDROID_HOME:?run inside nix develop}"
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
      -gpu swiftshader_indirect -port "${DEV#emulator-}" -no-snapshot -no-boot-anim > "$AVD/emulator.log" 2>&1 &
    for _ in $(seq 1 150); do
      [ "$(adb_dev shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ] && break
      sleep 2
    done
    echo "$DEV: Android $(adb_dev shell getprop ro.build.version.release | tr -d '\r'), $(adb_dev shell getprop ro.product.cpu.abilist | tr -d '\r')"
    ;;
  journey)
    # The Phone only journey on $DEV, under the emulator lock (one e2e run
    # at a time): screenshots and CAMSTEAD_RESULT lines in <out>.
    out=${2:?out dir}; shift 2
    mkdir -p "$out"; out=$(cd "$out" && pwd)
    (cd "$ROOT/app" && tool/lock.sh emulator tool/capture_shots.sh "$DEV" "$out" integration_test/h265_test.dart "$@")
    ;;
  codecs)
    # The HEVC and AVC decoders MediaCodec lists (WebRTC's Android decoder
    # factory offers H.265 when one is there, ADR 0049).
    adb_dev shell dumpsys media.player 2>/dev/null | grep -i -E "decoder|hevc|avc" | grep -i -E "hevc|avc" | sort -u | head -20
    adb_dev shell 'cmd media.codec list 2>/dev/null || true' | grep -i -E "hevc|avc" | head -20
    ;;
  camera)
    if [ "${2:-}" = stop ]; then
      [ -f "$CAM/pids" ] && xargs -r kill < "$CAM/pids" 2>/dev/null
      rm -f "$CAM/pids"; echo "test camera stopped"; exit 0
    fi
    camera_start
    ;;
  patterns)
    # 10 s loops for camstead-media's pattern_rtsp (the Mac has no ffmpeg):
    # an access unit delimiter before each picture, whole GOPs.
    dir=${2:?dir}; mkdir -p "$dir"
    ffmpeg -nostdin -v error -y -f lavfi -i "testsrc2=size=1280x720:rate=20" -t 10 -c:v libx265 -preset ultrafast \
      -tune zerolatency -b:v 1200k -pix_fmt yuv420p \
      -x265-params "keyint=40:min-keyint=40:scenecut=0:open-gop=0:bframes=0:repeat-headers=1:aud=1:log-level=error" "$dir/h265.hevc"
    ffmpeg -nostdin -v error -y -f lavfi -i "testsrc2=size=640x360:rate=10" -t 10 -c:v libx264 -preset ultrafast \
      -tune zerolatency -b:v 400k -g 10 -keyint_min 10 -sc_threshold 0 -x264-params aud=1 -pix_fmt yuv420p "$dir/sub.h264"
    ffmpeg -nostdin -v error -y -f lavfi -i "testsrc2=size=640x360:rate=10" -t 10 -c:v libx265 -preset ultrafast \
      -tune zerolatency -b:v 300k -pix_fmt yuv420p \
      -x265-params "keyint=10:min-keyint=10:scenecut=0:open-gop=0:bframes=0:repeat-headers=1:aud=1:log-level=error" "$dir/sub.hevc"
    ls -l "$dir"
    ;;
  fixture)
    out=$ROOT/hub/crates/camstead-media/tests/fixtures/h265_testsrc.rtp
    (cd "$ROOT/hub" && cargo run -q -p camstead-media --example record_rtp -- "rtsp://127.0.0.1:$RTSP/fixture" "$out" 3)
    ls -l "$out"
    ;;
  *)
    sed -n '2,19p' "$0"; exit 2 ;;
esac
