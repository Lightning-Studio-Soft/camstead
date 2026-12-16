#!/usr/bin/env bash
# Doorbell rings and answering them (ADR 0023) on an emulator, from the repo
# root in `nix develop` (README here):
#   docs/qa/2026-10-12-doorbell/doorbell_qa.sh <emulator serial> <out dir>
#
# This machine runs a fresh hub with a test-pattern camera named "Front
# Door" (mediamtx + ffmpeg, no real home, no speaker) and the self-hosted
# helper with real FCM (Camstead's Firebase project,
# cloud/private/firebase-service-account.json). The script is the hub's
# owner; the app is an admin it invites. The journey
# (integration_test/doorbell_test.dart) prints `CAMSTEAD_STEP <name>` and
# the doorbell is pressed (the hub's dev console: a 1 s visitor, with a demo
# illustration as its picture). For `answer`, the app goes to the
# background first, and the script captures the shade and taps Answer.
set -uo pipefail
DEVICE=${1:?emulator serial}
OUT=${2:?out dir}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-12-doorbell/private/run
rm -rf "$PRIV"
mkdir -p "$PRIV" "$OUT"
OUT=$(cd "$OUT" && pwd)
HOST=$(ip -4 route get 1.1.1.1 | sed -nE 's/.* src ([0-9.]+).*/\1/p')
HELPER=8798 PORT=18451 UDP=18561 DEV=8183 RTSP=8564
API=https://127.0.0.1:$PORT
pids=()
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
say() { printf '%s\n' "$*" | tee -a "$OUT/qa.txt"; }
call() { # method path [json]: as the owner
  curl -ksS -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" \
    -H 'content-type: application/json' ${3:+-d "$3"} < /dev/null
}
field() { grep -o "\"$1\":\"[^\"]*\"" | head -1 | cut -d'"' -f4; }
adbq() { adb -s "$DEVICE" "$@" < /dev/null; }

(cd "$ROOT/hub" && cargo build -q -p camstead-hub) || exit 1
(cd "$ROOT/cloud" && cargo build -q -p camstead-selfhost) || exit 1

# The picture: a demo illustration as a sub-stream JPEG.
ffmpeg -loglevel error -i "$ROOT/app/assets/demo/door_person.png" -vf scale=896:512 -q:v 4 -y "$OUT/demo.jpg" || exit 1

# The helper: rendezvous, push relay (real FCM) and pictures. A worktree
# has no cloud/private/: point FCM_SERVICE_ACCOUNT_FILE at the main
# checkout's.
FCM=${FCM_SERVICE_ACCOUNT_FILE:-$ROOT/cloud/private/firebase-service-account.json}
[ -f "$FCM" ] || { say "no FCM service account (FCM_SERVICE_ACCOUNT_FILE)"; exit 1; }
FCM_SERVICE_ACCOUNT_FILE="$FCM" PORT=$HELPER \
  DATA_DIR="$PRIV/helper" RUST_LOG=info "$ROOT/cloud/target/debug/camstead-helper" > "$PRIV/helper.log" 2>&1 &
pids+=($!)

# The camera: a test pattern.
printf 'logLevel: warn\nrtspAddress: :%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\npaths:\n  all_others:\n' "$RTSP" > "$PRIV/mediamtx.yml"
# mediamtx writes a self-signed certificate and key where it runs: private/.
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
ffmpeg -loglevel error -re -f lavfi -i testsrc2=size=896x512:rate=10 -c:v libx264 -preset ultrafast \
  -tune zerolatency -g 10 -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$RTSP/door" > "$PRIV/ffmpeg.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 60); do curl -s -o /dev/null "http://127.0.0.1:$HELPER/health" && break; sleep 0.5; done
curl -s -o /dev/null "http://127.0.0.1:$HELPER/health" || { say "the helper didn't start (private/run/helper.log)"; exit 1; }

# The hub, its helper locked to this one (an address the emulator reaches).
mkdir -p "$PRIV/hub"
RUST_LOG=info,str0m=warn "$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hub" --port $PORT \
  --udp-port $UDP --cloud-url "http://$HOST:$HELPER" --dev-http 127.0.0.1:$DEV run > "$PRIV/hub.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
link=$("$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hub" --port $PORT \
  --cloud-url "http://$HOST:$HELPER" pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(call POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | field token)
[ -n "$owner" ] || { say "the owner couldn't pair"; exit 1; }
cam=$(call POST /v1/cameras "{\"brand\":\"rtsp\",\"host\":\"\",\"username\":\"qa\",\"password\":\"test-pattern\",\"name\":\"Front Door\",\"mainUrl\":\"rtsp://127.0.0.1:$RTSP/door\"}" | field id)
[ -n "$cam" ] || { say "no camera"; exit 1; }
invite=$(call POST /v1/invites '{"role":"admin","expiresInMinutes":60}' | field uri)
case "$invite" in camstead://*) ;; *) say "no invite: $invite"; exit 1 ;; esac
say "a fresh hub (Home mode) with Front Door (test pattern), its helper at http://$HOST:$HELPER (real FCM)"

press() { # the doorbell is pressed for 1 s, with the demo picture
  curl -sS -o /dev/null -w '%{http_code}' -X POST --data-binary @"$OUT/demo.jpg" \
    "http://127.0.0.1:$DEV/dev/cameras/$cam/simulate/visitor?seconds=1" < /dev/null
}

# Taps the notification action (or text) named $1 in the open shade.
tap_text() {
  adbq shell uiautomator dump /sdcard/doorbell_ui.xml > /dev/null
  local node
  node=$(adbq exec-out cat /sdcard/doorbell_ui.xml | tr '>' '\n' |
    grep -i "text=\"$1\"" | grep -o 'bounds="[^"]*"' | head -1)
  [ -n "$node" ] || return 1
  # bounds="[x1,y1][x2,y2]"
  read -r x1 y1 x2 y2 < <(printf '%s' "$node" | tr -c '0-9' ' ')
  adbq shell input tap $(((x1 + x2) / 2)) $(((y1 + y2) / 2))
}

cd "$ROOT/app" || exit 1
tool/capture_shots.sh "$DEVICE" "$OUT" integration_test/doorbell_test.dart \
  --dart-define=ENABLE_PUSH=true --dart-define=PAIR_URI="$invite" \
  --dart-define=DEV_MENU=true --dart-define=DEMO_LIVE_EVENTS=false 2>&1 | tee "$OUT/journey.log" |
  while IFS= read -r line; do
    case "$line" in
      *"CAMSTEAD_STEP answer"*)
        # The app in the background, then the doorbell.
        adbq shell input keyevent KEYCODE_HOME
        sleep 2
        say "ring (app in the background): $(press)"
        sleep 6
        adbq shell cmd statusbar expand-notifications
        sleep 2
        adbq exec-out screencap -p > "$OUT/doorbell_04_notification.png"
        if tap_text Answer; then
          say "Answer tapped in the shade"
        elif tap_text Doorbell; then
          say "no Answer button in view: the alert itself tapped"
        else
          say "FAILED: no doorbell alert in the shade"
          adbq shell cmd statusbar collapse
        fi
        ;;
      *"CAMSTEAD_STEP dismiss"*)
        # The app in the background; Dismiss in the shade, then back.
        adbq shell input keyevent KEYCODE_HOME
        sleep 2
        say "ring (dismiss, app in the background): $(press)"
        sleep 6
        adbq shell cmd statusbar expand-notifications
        sleep 2
        if tap_text Dismiss; then
          say "Dismiss tapped in the shade"
        else
          say "FAILED: no Dismiss in the shade"
        fi
        sleep 3
        adbq exec-out screencap -p > "$OUT/doorbell_08_after_dismiss.png"
        adbq shell cmd statusbar collapse
        adbq shell monkey -p com.mycamstead.app -c android.intent.category.LAUNCHER 1 > /dev/null
        ;;
      *"CAMSTEAD_STEP presses"*)
        for i in 1 2 3 4 5; do
          say "press $i: $(press)"
          sleep 2
        done
        ;;
      *"CAMSTEAD_STEP "*)
        name=${line##*CAMSTEAD_STEP }
        say "ring ($name): $(press)"
        ;;
    esac
  done
status=${PIPESTATUS[0]}
say "journey exit=$status"
hublog() { sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log"; }
say "hub: presses $(hublog | grep -c 'event started.*kind="visitor"'), rings $(hublog | grep -c 'doorbell ring'), held back $(hublog | grep -c 'doorbell pressed again')"
hublog | grep -E 'doorbell (ring|pressed again)|push sent .*kind="visitor"' |
  sed -E 's/^([0-9T:-]+)\.[0-9]+Z +[A-Z]+ [^ ]+: /\1Z /' | sed 's/^/hub: /' | tee -a "$OUT/qa.txt"
exit "$status"
