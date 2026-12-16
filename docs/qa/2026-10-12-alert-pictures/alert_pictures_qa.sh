#!/usr/bin/env bash
# Notification controls and alert pictures (ADR 0019) on an emulator, from
# the repo root in `nix develop` (README here):
#   docs/qa/2026-10-12-alert-pictures/alert_pictures_qa.sh <emulator serial> <out dir>
#
# This machine runs a fresh hub with a test-pattern camera (mediamtx +
# ffmpeg, no real home) and the self-hosted helper with real FCM (Camstead's
# Firebase project, cloud/private/firebase-service-account.json). The script
# is the hub's owner; the app is an admin it invites. The journey
# (integration_test/alert_pictures_test.dart) prints `CAMSTEAD_STEP <name>`
# and the camera "sees" a person (the hub's dev console), with a demo
# illustration as its picture. The notification shade is captured here.
set -uo pipefail
DEVICE=${1:?emulator serial}
OUT=${2:?out dir}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-12-alert-pictures/private/run
rm -rf "$PRIV"
mkdir -p "$PRIV" "$OUT"
OUT=$(cd "$OUT" && pwd)
HOST=$(ip -4 route get 1.1.1.1 | sed -nE 's/.* src ([0-9.]+).*/\1/p')
HELPER=8797 PORT=18450 UDP=18560 DEV=8182
API=https://127.0.0.1:$PORT
pids=()
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
say() { printf '%s\n' "$*" | tee -a "$OUT/qa.txt"; }
call() { # method path [json]: as the owner
  curl -ksS -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" \
    -H 'content-type: application/json' ${3:+-d "$3"}
}
# The first "<name>":"<value>" in a JSON answer (a camera's own id, not its
# streams').
field() { grep -o "\"$1\":\"[^\"]*\"" | head -1 | cut -d'"' -f4; }
pictures() { find "$PRIV/helper/pictures" -name '*.json' 2>/dev/null | wc -l; }

(cd "$ROOT/hub" && cargo build -q -p camstead-hub) || exit 1
(cd "$ROOT/cloud" && cargo build -q -p camstead-selfhost) || exit 1

# The picture: a demo illustration as a sub-stream JPEG.
ffmpeg -loglevel error -i "$ROOT/app/assets/demo/yard_person.png" -vf scale=896:512 -q:v 4 -y "$OUT/demo.jpg" || exit 1

# The helper: rendezvous, push relay (real FCM) and pictures.
FCM_SERVICE_ACCOUNT_FILE="$ROOT/cloud/private/firebase-service-account.json" PORT=$HELPER \
  DATA_DIR="$PRIV/helper" RUST_LOG=info "$ROOT/cloud/target/debug/camstead-helper" > "$PRIV/helper.log" 2>&1 &
pids+=($!)

# The camera: a test pattern.
printf 'logLevel: warn\nrtspAddress: :8554\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\npaths:\n  all_others:\n' > "$PRIV/mediamtx.yml"
# mediamtx writes a self-signed certificate and key where it runs: private/.
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
ffmpeg -loglevel error -re -f lavfi -i testsrc2=size=896x512:rate=10 -c:v libx264 -preset ultrafast \
  -tune zerolatency -g 10 -pix_fmt yuv420p -f rtsp rtsp://127.0.0.1:8554/porch > "$PRIV/ffmpeg.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 60); do curl -s -o /dev/null "http://127.0.0.1:$HELPER/health" && break; sleep 0.5; done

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
cam=$(call POST /v1/cameras '{"brand":"rtsp","host":"","username":"qa","password":"test-pattern","name":"Porch","mainUrl":"rtsp://127.0.0.1:8554/porch"}' | field id)
[ -n "$cam" ] || { say "no camera"; exit 1; }
invite=$(call POST /v1/invites '{"role":"admin","expiresInMinutes":60}' | field uri)
case "$invite" in camstead://*) ;; *) say "no invite: $invite"; exit 1 ;; esac
say "a fresh hub with Porch (test pattern), its helper at http://$HOST:$HELPER (real FCM)"

person() { # the camera sees a person, with the demo picture
  curl -sS -o /dev/null -w '%{http_code}' -X POST --data-binary @"$OUT/demo.jpg" \
    "http://127.0.0.1:$DEV/dev/cameras/$cam/simulate/person"
}


cd "$ROOT/app" || exit 1
tool/capture_shots.sh "$DEVICE" "$OUT" integration_test/alert_pictures_test.dart \
  --dart-define=ENABLE_PUSH=true --dart-define=PAIR_URI="$invite" \
  --dart-define=DEV_MENU=true --dart-define=DEMO_LIVE_EVENTS=false 2>&1 | tee "$OUT/journey.log" |
  while IFS= read -r line; do
    case "$line" in
      *"CAMSTEAD_STEP shade"*)
        sleep 1
        adb -s "$DEVICE" shell cmd statusbar expand-notifications
        sleep 2
        adb -s "$DEVICE" exec-out screencap -p > "$OUT/pictures_02_notification.png"
        adb -s "$DEVICE" shell cmd statusbar collapse
        say "the notification shade captured"
        ;;
      *"CAMSTEAD_STEP words"*)
        before=$(pictures)
        say "person (pictures off): $(person)"
        sleep 15
        [ "$(pictures)" = "$before" ] && say "no picture left at the helper" || say "FAILED: a picture was left"
        ;;
      *"CAMSTEAD_STEP "*)
        name=${line##*CAMSTEAD_STEP }
        say "person ($name): $(person)"
        ;;
    esac
  done
status=${PIPESTATUS[0]}
say "journey exit=$status"
say "pictures left at the helper: $(pictures)"
grep -o 'alert picture shown ([0-9]* bytes)' "$OUT/journey.log" | sed 's/^/phone: /' | tee -a "$OUT/qa.txt"
sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -E 'alert picture left|push sent' |
  sed -E 's/^([0-9T:-]+)\.[0-9]+Z +[A-Z]+ [^ ]+: /\1Z /' | sed 's/^/hub: /' | tee -a "$OUT/qa.txt"
grep -c 'picture left' "$PRIV/helper.log" | sed 's/^/helper: pictures taken: /' | tee -a "$OUT/qa.txt"
exit "$status"
