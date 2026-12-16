#!/usr/bin/env bash
# Brand presets (ADR 0052): test patterns at camera brands' own RTSP paths,
# behind a login, added to a fresh hub by preset. From the repo root, in
# `nix develop` (README here), one step at a time:
#
#   presets_qa.sh camera start|stop   mediamtx on :18990 (digest login qa-brand / Pattern-1):
#                                     qa_main (H.264 1280x720), qa_sub (H.264 640x360),
#                                     qa_h265 (H.265 1280x720), relayed on demand to the
#                                     brands' paths (Streaming/Channels/101, cam/realmonitor,
#                                     stream1, videoMain, axis-media/media.amp, …)
#   presets_qa.sh hub <out>           a fresh hub: the catalog, every brand added with
#                                     POST /v1/cameras and its preset, a headless viewer's
#                                     frames from each, a wrong password (counted at the
#                                     camera), no stream, a pasted link's login, what the
#                                     hub stored
#   presets_qa.sh emulator            an API 36 x86_64 AVD of its own on emulator-5602
#   presets_qa.sh journey <out>       the Phone only journey there
#                                     (integration_test/brand_presets_test.dart)
#
# Test patterns only: never the test camera. The hub runs with
# CAMSTEAD_BRAND_SCAN=off, so its discovery sends no brand probes to the
# home network (the test camera is on it). Nothing but this script and
# the README is committed; the camera, AVD and runs live in app/build
# (gitignored), docs/qa/**/private or <out>.
set -uo pipefail
ROOT=$(git rev-parse --show-toplevel)
CAM=$ROOT/app/build/cam-presets
AVD=$ROOT/app/build/avd-presets
NAME=camstead_presets_api36
DEV=${DEV:-emulator-5602}
RTSP=${RTSP:-18990}
USER_=qa-brand
PASS_=Pattern-1

# Each brand path and the pattern it relays (main and sub of each preset).
RELAYS=(
  "Streaming/Channels/101 qa_main" "Streaming/Channels/102 qa_sub"
  "Streaming/Channels/201 qa_main" "Streaming/Channels/202 qa_sub"
  "cam/realmonitor qa_main"
  "stream1 qa_main" "stream2 qa_sub"
  "videoMain qa_main" "videoSub qa_sub"
  "axis-media/media.amp qa_main"
  "media/video1 qa_main" "media/video2 qa_sub"
  "ch01/0 qa_main" "ch01/1 qa_sub"
  "live/ch0 qa_main" "live/ch1 qa_sub"
  "MediaInput/stream_1 qa_h265" "MediaInput/stream_2 qa_sub"
  "live0 qa_main"
  "ch0_0.h264 qa_main" "ch0_1.h264 qa_sub"
)

camera_start() {
  mkdir -p "$CAM"
  {
    printf 'logLevel: info\nrtspAddress: :%s\nrtpAddress: :18992\nrtcpAddress: :18993\n' "$RTSP"
    printf 'rtmp: no\nhls: no\nwebrtc: no\nsrt: no\napi: no\nmoq: no\n'
    # Cameras answer with digest (Hikvision, Dahua): so does this one.
    printf 'rtspAuthMethods: [digest]\nauthMethod: internal\nauthInternalUsers:\n'
    printf '  - user: any\n    ips: ["127.0.0.1/32"]\n    permissions:\n      - action: publish\n'
    printf '  - user: relay\n    pass: relay-only\n    ips: ["127.0.0.1/32"]\n    permissions:\n      - action: read\n'
    printf '  - user: %s\n    pass: %s\n    permissions:\n      - action: read\n' "$USER_" "$PASS_"
    printf 'paths:\n  qa_main:\n  qa_sub:\n  qa_h265:\n'
    for r in "${RELAYS[@]}"; do
      set -- $r
      printf '  %s:\n    source: rtsp://relay:relay-only@127.0.0.1:%s/%s\n    sourceOnDemand: yes\n' "$1" "$RTSP" "$2"
    done
  } > "$CAM/mediamtx.yml"
  (cd "$CAM" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$CAM/mediamtx.log" 2>&1 &
  echo $! > "$CAM/pids"
  sleep 4
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=1280x720:rate=15" -c:v libx264 \
    -preset ultrafast -tune zerolatency -b:v 1500k -g 30 -keyint_min 30 -sc_threshold 0 \
    -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$RTSP/qa_main" > "$CAM/ffmpeg-main.log" 2>&1 &
  echo $! >> "$CAM/pids"
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=640x360:rate=10" -c:v libx264 \
    -preset ultrafast -tune zerolatency -b:v 400k -g 10 -keyint_min 10 -sc_threshold 0 \
    -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$RTSP/qa_sub" > "$CAM/ffmpeg-sub.log" 2>&1 &
  echo $! >> "$CAM/pids"
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=1280x720:rate=15" \
    -c:v libx265 -preset ultrafast -tune zerolatency -b:v 1000k -pix_fmt yuv420p \
    -x265-params "keyint=30:min-keyint=30:scenecut=0:open-gop=0:bframes=0:repeat-headers=1:log-level=error" \
    -f rtsp "rtsp://127.0.0.1:$RTSP/qa_h265" > "$CAM/ffmpeg-h265.log" 2>&1 &
  echo $! >> "$CAM/pids"
  sleep 4
  for p in qa_main qa_sub qa_h265 Streaming/Channels/101 "cam/realmonitor?channel=2&subtype=1"; do
    printf '%s: ' "$p"
    ffprobe -v error -rtsp_transport tcp -show_entries stream=codec_name,width,height -of csv=p=0 \
      "rtsp://$USER_:$PASS_@127.0.0.1:$RTSP/$p" | tr '\n' ' '
    echo
  done
}

hub_run() { # out
  OUT=$1
  QA=$ROOT/docs/qa/2026-10-18-brand-presets
  PRIV=$QA/private/hub
  rm -rf "$PRIV"; mkdir -p "$PRIV/hub" "$OUT"
  OUT=$(cd "$OUT" && pwd)
  PORT=19343 UDP=19353 DEV=19383
  # shellcheck source=../2026-10-17-hub-recording/lib.sh
  . "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
  trap 'for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done' EXIT
  : > "$OUT/qa.txt"
  # No brand probes on this machine's home network: the test camera is there.
  export CAMSTEAD_BRAND_SCAN=off
  (cd "$ROOT/hub" && cargo build -q -p camstead-hub --example live_probe) || exit 1
  start_hub
  say "the hub: $(git -C "$ROOT" log -1 --format='%h') + this change; camera: mediamtx :$RTSP (presets_qa.sh camera start)"

  local cat
  cat=$(hub GET /v1/catalog)
  say "catalog: $(jq '.brands | length' <<< "$cat") brands, $(jq '[.brands[].presets[]] | length' <<< "$cat") presets listed; with ?all=true: $(hub GET '/v1/catalog?all=true' | jq '[.brands[].presets[]] | length')"
  say ""
  say "### Added by preset (POST /v1/cameras {preset, host, username, password, channel?})"
  say "preset | channel | HTTP | camera | streams (id codec size) | ms | viewer (sub, 4 s)"
  add() { # preset [channel] [name]: prints the reply
    local body
    body=$(jq -cn --arg p "$1" --arg h "127.0.0.1:$RTSP" --arg u "$USER_" --arg pw "${PW:-$PASS_}" \
      --argjson ch "${2:-null}" --arg n "${3:-}" \
      '{preset:$p, host:$h, username:$u, password:$pw} + (if $ch == null then {} else {channel:$ch} end) + (if $n == "" then {} else {name:$n} end)')
    curl -ksS -w '\n%{http_code}' -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" \
      -H 'content-type: application/json' -d "$body"
  }
  fails=0
  for spec in hikvision "hikvision-nvr 2" dahua "dahua-nvr 2" tapo foscam axis uniview "swann 1" wansview i-pro yi-hack; do
    set -- $spec
    t0=$(ms)
    r=$(add "$1" "${2:-}")
    code=$(tail -1 <<< "$r"); body=$(sed '$d' <<< "$r")
    t1=$(ms)
    id=$(jq -r '.id // empty' <<< "$body")
    if [ "$code" != 201 ] || [ -z "$id" ]; then
      say "$1 | ${2:--} | $code | $(jq -c . <<< "$body") | - | $((t1 - t0)) | -"
      fails=$((fails + 1)); continue
    fi
    cam=$id; wait_online
    streams=$(jq -r '[.streams[] | "\(.id) \(.codec) \(.width)x\(.height)"] | join(", ")' <<< "$body")
    view=$("$ROOT/hub/target/debug/examples/live_probe" "$API" "$owner" "$id" sub 4 both 2>&1 | tail -1)
    say "$1 | ${2:--} | $code | $(jq -r '"\(.name) (\(.brand), \(.model))"' <<< "$body") | $streams | $((t1 - t0)) | $view"
    grep -q 'frames' <<< "$view" || fails=$((fails + 1))
  done

  say ""
  say "### A wrong password: one try, then the hub stops"
  # mediamtx warns once per refused login ("WAR … failed to authenticate"),
  # then logs the connection closing.
  before=$(grep -c 'WAR .*failed to authenticate' "$CAM/mediamtx.log" || true)
  r=$(PW=not-it add dahua-nvr 3)
  sleep 1
  after=$(grep -c 'WAR .*failed to authenticate' "$CAM/mediamtx.log" || true)
  say "dahua-nvr channel 3, password not-it: $(tail -1 <<< "$r") $(sed '$d' <<< "$r")"
  say "refused logins mediamtx logged for it: $((after - before)) (one DESCRIBE; the sub stream wasn't tried)"
  grep -i 'authentication' "$CAM/mediamtx.log" | tail -3 | sed 's/^/  mediamtx: /' | tee -a "$OUT/qa.txt"

  say ""
  say "### No stream at a brand's paths, nothing at an address"
  r=$(add milesight); say "milesight (/main, /sub not served): $(tail -1 <<< "$r") $(sed '$d' <<< "$r")"
  r=$(curl -ksS -w '\n%{http_code}' -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' \
    -d "{\"preset\":\"tapo\",\"host\":\"127.0.0.1:9\",\"username\":\"$USER_\",\"password\":\"$PASS_\"}")
  say "tapo at 127.0.0.1:9 (nothing there): $(tail -1 <<< "$r") $(sed '$d' <<< "$r")"

  say ""
  say "### A pasted link with its login inside (eufy's app shows one)"
  r=$(curl -ksS -w '\n%{http_code}' -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' \
    -d "{\"preset\":\"eufy\",\"host\":\"\",\"username\":\"\",\"password\":\"\",\"mainUrl\":\"rtsp://$USER_:$PASS_@127.0.0.1:$RTSP/live0\"}")
  body=$(sed '$d' <<< "$r"); id=$(jq -r '.id // empty' <<< "$body")
  say "eufy link: $(tail -1 <<< "$r") $(jq -c '{name, brand, host}' <<< "$body")"
  if [ -n "$id" ]; then
    cam=$id; wait_online
    say "  viewer: $("$ROOT/hub/target/debug/examples/live_probe" "$API" "$owner" "$id" sub 4 both 2>&1 | tail -1)"
  fi

  say ""
  say "### What the hub stored (hub.db: cameras' links and logins)"
  sleep 1
  nix shell nixpkgs#sqlite -c sqlite3 "$PRIV/hub/hub.db" \
    "select name, brand, username, json_extract(info_json, '\$.extra.mainUrl'), json_extract(info_json, '\$.extra.preset') from cameras order by created_at" \
    | sed 's/^/  /' | tee -a "$OUT/qa.txt"
  leaks=$(nix shell nixpkgs#sqlite -c sqlite3 "$PRIV/hub/hub.db" "select count(*) from cameras where info_json like '%$PASS_%'")
  say "links or details holding the password: $leaks (the password column is the hub's own)"
  say "the hub's log lines with the password: $(grep -c "$PASS_" "$PRIV/hub.log")"
  say ""
  say "cameras that didn't add or play: $fails; hub log errors: $(sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -c ' ERROR ')"
  sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -E "preset|ONVIF|camera added" > "$OUT/hub_presets.log"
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
    echo "$DEV: Android $(adb_dev shell getprop ro.build.version.release | tr -d '\r')"
    ;;
  journey)
    # Under the emulator lock (one e2e run at a time): screenshots and
    # CAMSTEAD_RESULT lines in <out>.
    out=${2:?out dir}; shift 2
    mkdir -p "$out"; out=$(cd "$out" && pwd)
    (cd "$ROOT/app" && tool/lock.sh emulator tool/capture_shots.sh "$DEV" "$out" integration_test/brand_presets_test.dart "$@")
    ;;
  camera)
    if [ "${2:-}" = stop ]; then
      [ -f "$CAM/pids" ] && xargs -r kill < "$CAM/pids" 2>/dev/null
      rm -f "$CAM/pids"; echo "test camera stopped"; exit 0
    fi
    camera_start
    ;;
  *)
    sed -n '2,24p' "$0"; exit 2 ;;
esac
