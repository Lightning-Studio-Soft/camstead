#!/usr/bin/env bash
# "Use as hub" on a real Android phone (a Moto G Play) with a Reolink
# E1 Pro; README here. From the repo root, inside `nix develop`, after
# `make -C app native`:
#   docs/qa/2026-11-18-hub-platforms/android/moto_qa.sh build
#   app/tool/lock.sh camera docs/qa/2026-11-18-hub-platforms/android/moto_qa.sh run [minutes]
#   RUN=pattern docs/qa/2026-11-18-hub-platforms/android/moto_qa.sh run [minutes]   (no camera: a test pattern)
# PROBE=<live_probe with PROBE_IP>; the camera's login
# reaches only the journey, as --dart-define-from-file=~/.config/camstead/cam.env.
#
# run, holding the phone's lock (/tmp/camstead-moto.lock):
#  1. the journey (use_as_hub_moto_test.dart, copied into app/integration_test
#     for the run): Phone only, the camera added with the test login, live
#     view on the phone, Use as hub on (home network only), an invite;
#  2. this machine pairs on the phone's LAN address (the pinned certificate
#     checked against the invite), lists the camera, plays its live video
#     over WebRTC with live_probe (frames counted, ffprobed);
#  3. a manual recording on the phone hub, sub and main, downloaded and
#     ffprobed;
#  4. the app in the background for [minutes]: the hub answers throughout,
#     live video again at the end, the service in the foreground;
#  5. the normal build installed over the journey's, opened once; then the
#     app swiped away from Recents for [minutes]: the same checks;
#  6. cleanup journey: Use as hub off, the camera removed; the LAN address
#     closed and the service gone.
# Everything with the camera's picture or LAN addresses goes in private/;
# results.txt here has addresses masked.
set -uo pipefail
cmd=${1:?build|run}
MIN=${2:-3}
SERIAL=${SERIAL:?set SERIAL to the adb serial of the phone}
export ANDROID_ADB_SERVER_PORT=${ANDROID_ADB_SERVER_PORT:-5049}
ROOT=$(git rev-parse --show-toplevel)
QA=$ROOT/docs/qa/2026-11-18-hub-platforms/android
RUN=${RUN:-camera}   # camera: the test E1 Pro; pattern: a test pattern served here
PRIVROOT=$QA/private
PRIV=$PRIVROOT/$RUN
RTSP_PORT=${RTSP_PORT:-18554}
PKG=com.mycamstead.app
PROBE=${PROBE:-$ROOT/hub/target/debug/examples/live_probe}
CAMENV=$HOME/.config/camstead/cam.env
LINK=$ROOT/app/integration_test/use_as_hub_moto_test.dart
LOCK=/tmp/camstead-moto.lock
FV=$(sed -n 's/.*"flutter": "\(.*\)".*/\1/p' "$ROOT/app/.fvmrc")
export PATH=$HOME/fvm/versions/$FV/bin:$PATH
JQ=$(nix shell nixpkgs#jq -c sh -c 'command -v jq')
OPENSSL=$(nix shell nixpkgs#openssl.bin -c sh -c 'command -v openssl')
DEFINES=(--dart-define=CAMSTEAD_ENV=e2e --dart-define=DEV_MENU=true --dart-define=DEMO_LIVE_EVENTS=false)
mkdir -p "$PRIV"
a() { adb -s "$SERIAL" "$@" < /dev/null; }
mask() { sed -E 's/127\.0\.0\.1/LOOPBACK/g; s/([0-9]{1,3}\.){3}[0-9]{1,3}/<lan>/g; s/LOOPBACK/127.0.0.1/g'; }
say() { printf '%s\n' "$*" | tee -a "$PRIV/results_full.txt" | mask | tee -a "$QA/results_$RUN.txt"; }
stamp() { date +%H:%M:%S; }

if [ "$cmd" = build ]; then
  cd "$ROOT/app" || exit 1
  tool/lock.sh gradle flutter build apk --debug "${DEFINES[@]}" > "$PRIVROOT/build.log" 2>&1 || { echo "build failed: private/build.log"; exit 1; }
  cp build/app/outputs/flutter-apk/app-debug.apk "$PRIVROOT/app-normal.apk"
  unzip -l "$PRIVROOT/app-normal.apk" | grep -E 'lib/[^/]+/lib(camstead_embed|flutter)\.so' | awk '{print $1, $4}' | tee "$QA/apk_libs.txt"
  exit 0
fi
[ "$cmd" = run ] || { echo "usage: $0 build|run [minutes]"; exit 2; }
[ -x "$PROBE" ] || { echo "no live_probe at $PROBE"; exit 1; }

# The phone's lock, for the whole run.
took=
for _ in $(seq 1 360); do
  if mkdir "$LOCK" 2>/dev/null; then took=1; echo "hub-android run, moto_qa.sh $$, $(date)" > "$LOCK/owner"; break; fi
  sleep 5
done
[ -n "$took" ] || { echo "the Moto's lock is held: $(cat "$LOCK/owner" 2>/dev/null)"; exit 1; }
jpid=
pat=()
cleanup() {
  [ -n "$jpid" ] && kill -TERM -- "-$jpid" 2>/dev/null
  for p in "${pat[@]}"; do kill "$p" 2>/dev/null; done
  [ "$RUN" = pattern ] && a reverse --remove "tcp:$RTSP_PORT" 2>/dev/null
  # The phone is shared: its rotation settings go back as they were.
  [ -n "${rot_auto:-}" ] && a shell settings put system accelerometer_rotation "$rot_auto"
  [ -n "${rot_user:-}" ] && a shell settings put system user_rotation "$rot_user"
  [ -f "$LINK" ] && rm -f "$LINK"
  [ -n "$took" ] && rm -rf "$LOCK"
}
trap cleanup EXIT
: > "$QA/results_$RUN.txt"
: > "$PRIV/results_full.txt"
say "run $(date -Iseconds) on $(a shell getprop ro.product.model | tr -d '\r'), Android $(a shell getprop ro.build.version.release | tr -d '\r'), ABIs $(a shell getprop ro.product.cpu.abilist | tr -d '\r')"

# Portrait for the run (the journeys tap where a portrait phone shows
# things; the Moto is often left in landscape), put back on exit.
rot_auto=$(a shell settings get system accelerometer_rotation | tr -d '\r')
rot_user=$(a shell settings get system user_rotation | tr -d '\r')
a shell settings put system accelerometer_rotation 0
a shell settings put system user_rotation 0
say "rotation: portrait for the run (was auto=$rot_auto user=$rot_user, put back on exit)"

# Never over a store build (a person's own cameras).
if a shell pm list packages "$PKG" | tr -d '\r' | grep -qx "package:$PKG"; then
  inst=$(a shell dumpsys package "$PKG" | tr -d '\r' | grep -m1 -o 'installerPackageName=[^ ]*')
  case "$inst" in
    *vending*|*huawei*|*amazon*|*galaxy*) say "BLOCKED: a store build is installed ($inst)"; exit 1 ;;
  esac
  say "an earlier test install is there ($inst): the journey replaces it"
fi

cp "$QA/use_as_hub_moto_test.dart" "$LINK"
journey() { # out-dir log [defines…]
  local dir=$1 log=$2; shift 2
  (cd "$ROOT/app" && exec setsid tool/lock.sh gradle tool/capture_shots.sh "$SERIAL" "$dir" \
    integration_test/use_as_hub_moto_test.dart "${DEFINES[@]}" "$@" --no-uninstall) > "$log" 2>&1 &
  jpid=$!
}

# 1. The journey on the phone.
say "$(stamp) 1. journey: Phone only, the camera, live view on the phone, Use as hub"
if [ "$RUN" = pattern ]; then
  # A test pattern (no real home) with the E1 Pro's shape: main 20 fps,
  # keyframe 2 s; sub 896x512 10 fps, keyframe 1 s. mediamtx on this
  # machine, reached from the phone through `adb reverse` (the RTSP is TCP).
  mkdir -p "$PRIV/pattern"
  printf 'logLevel: warn\nrtspAddress: :%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\npaths:\n  all_others:\n' "$RTSP_PORT" > "$PRIV/pattern/mediamtx.yml"
  (cd "$PRIV/pattern" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/pattern/mediamtx.log" 2>&1 &
  pat+=($!)
  for _ in $(seq 1 60); do (echo > "/dev/tcp/127.0.0.1/$RTSP_PORT") 2>/dev/null && break; sleep 1; done
  ffmpeg -loglevel error -re -f lavfi -i testsrc2=size=1280x720:rate=20 -c:v libx264 -preset ultrafast -tune zerolatency \
    -g 40 -pix_fmt yuv420p -rtsp_transport tcp -f rtsp "rtsp://127.0.0.1:$RTSP_PORT/main" > "$PRIV/pattern/ffmpeg_main.log" 2>&1 &
  pat+=($!)
  ffmpeg -loglevel error -re -f lavfi -i testsrc2=size=896x512:rate=10 -c:v libx264 -preset ultrafast -tune zerolatency \
    -g 10 -pix_fmt yuv420p -rtsp_transport tcp -f rtsp "rtsp://127.0.0.1:$RTSP_PORT/sub" > "$PRIV/pattern/ffmpeg_sub.log" 2>&1 &
  pat+=($!)
  sleep 3
  a reverse "tcp:$RTSP_PORT" "tcp:$RTSP_PORT" > /dev/null || { say "FAILED: adb reverse"; exit 1; }
  say "test pattern: main 1280x720 20 fps, sub 896x512 10 fps, on the phone's 127.0.0.1:$RTSP_PORT (adb reverse)"
  journey "$PRIV/journey" "$PRIV/journey.log" "--dart-define=RTSP_URL=rtsp://127.0.0.1:$RTSP_PORT/main" \
    "--dart-define=RTSP_SUB_URL=rtsp://127.0.0.1:$RTSP_PORT/sub"
else
  journey "$PRIV/journey" "$PRIV/journey.log" "--dart-define-from-file=$CAMENV"
fi
for _ in $(seq 1 1500); do
  grep -q 'CAMSTEAD_RESULT HUB_QA_READY' "$PRIV/journey.log" && break
  kill -0 "$jpid" 2>/dev/null || { say "FAILED: the journey ended early (private/journey.log)"; tail -30 "$PRIV/journey.log" | mask; exit 1; }
  sleep 1
done
grep -q 'CAMSTEAD_RESULT HUB_QA_READY' "$PRIV/journey.log" || { say "FAILED: the journey never got ready"; exit 1; }
sed 's/^/   /' "$PRIV/journey/results.txt" | while IFS= read -r l; do say "$l"; done

# 2. A second client on the LAN: this machine.
invite=$(a shell run-as "$PKG" cat files/qa_invite | tr -d '\r')
param() { printf '%s' "$invite" | tr '?&' '\n\n' | sed -n "s/^$1=//p" | head -1; }
addr=$(param a | sed 's/%2C/,/g; s/%3A/:/g' | cut -d, -f1)
fp=$(param fp)
code=$(param c)
API=https://$addr
phone_ip=${addr%:*}
host_ip=$(ip -4 route get "$phone_ip" | sed -nE 's/.* src ([0-9.]+).*/\1/p')
hub_id() { curl -sk --max-time 4 "$API/v1/hub" | "$JQ" -r '.id // empty' 2>/dev/null; }
id=$(hub_id)
[ -n "$id" ] && say "2. the hub answers on the phone's LAN address $addr" || { say "2. FAILED: nothing on $addr"; exit 1; }
got=$("$OPENSSL" s_client -connect "$addr" < /dev/null 2>/dev/null | "$OPENSSL" x509 -outform DER |
  "$OPENSSL" dgst -sha256 -binary | base64 | tr '+/' '-_' | tr -d '=')
[ -n "$got" ] && [ "$got" = "$fp" ] && say "   pin: the certificate served on the LAN is the invite's fingerprint" ||
  say "   FAILED pin: served certificate doesn't match the invite"
pair=$(curl -sk --max-time 15 -X POST "$API/v1/pair" -H 'content-type: application/json' \
  -d "{\"code\":\"$code\",\"deviceName\":\"Moto QA (workstation)\",\"platform\":\"desktop\"}")
token=$(printf '%s' "$pair" | "$JQ" -r '.token // empty')
[ -n "$token" ] && say "   paired this machine as $(printf '%s' "$pair" | "$JQ" -r .role)" || { say "   FAILED pairing: $(printf '%s' "$pair" | head -c 200)"; exit 1; }
req() { # method path [body]
  curl -sk --max-time 30 -X "$1" "$API$2" -H "Authorization: Bearer $token" ${3:+-H 'content-type: application/json' -d "$3"}
}
unauth=$(curl -sk -o /dev/null -w '%{http_code}' --max-time 5 "$API/v1/cameras")
say "   /v1/cameras without a token: HTTP $unauth"
cams=$(req GET /v1/cameras)
cam=$(printf '%s' "$cams" | "$JQ" -r '.cameras[0].id // empty')
printf '%s' "$cams" | "$JQ" -c '.cameras[] | {id, brand, model, status, name}' > "$PRIV/cameras.json" 2>/dev/null
say "   cameras: $(printf '%s' "$cams" | "$JQ" -c '[.cameras[] | {brand, model, status}]')"
[ -n "$cam" ] || { say "   FAILED: no camera"; exit 1; }
if [ "$RUN" = camera ]; then
leak=$(printf '%s' "$cams" | grep -c -F -f <(sed -n 's/^CAM_PASS=//p' "$CAMENV" | tr -d '"') || true)
[ "$leak" = 0 ] && say "   the camera's password is in no API answer (/v1/cameras)" || say "   FAILED: the password is in /v1/cameras"
fi

probe() { # name stream seconds
  PROBE_IP=$host_ip "$PROBE" "$API" "$token" "$cam" "$2" "$3" both "$PRIV/$1.annexb" > "$PRIV/$1.log" 2>&1
  local ff
  ff=$(ffprobe -v error -f h264 -count_frames -select_streams v:0 \
    -show_entries stream=codec_name,width,height,nb_read_frames -of csv=p=0 "$PRIV/$1.annexb" 2>/dev/null)
  say "   $1 ($2, $3 s): $(grep -v '^\s*$' "$PRIV/$1.log" | tail -2 | tr '\n' ' ') | ffprobe: ${ff:-none}"
}
say "$(stamp)    live video from the phone hub to this machine (WebRTC, live_probe)"
probe live_sub sub 20
probe live_main main 20

# 3. Recording on the phone hub.
rec() { # name stream seconds
  local r rid stop
  r=$(req POST "/v1/cameras/$cam/recording" "{\"stream\":\"$2\"}")
  rid=$(printf '%s' "$r" | "$JQ" -r '(.clip // .).id // empty')
  [ -n "$rid" ] || { say "   FAILED $1: no recording: $(printf '%s' "$r" | head -c 200)"; return; }
  sleep "$3"
  stop=$(req DELETE "/v1/cameras/$cam/recording/$rid")
  printf '%s\n' "$stop" > "$PRIV/$1_stop.json"
  curl -sk --max-time 60 "$API/v1/clips/$rid" -H "Authorization: Bearer $token" -o "$PRIV/$1.mp4"
  local ff
  ff=$(ffprobe -v error -count_packets -select_streams v:0 -show_entries stream=codec_name,width,height,nb_read_packets \
    -show_entries format=duration -of default=nw=1 "$PRIV/$1.mp4" 2>/dev/null | tr '\n' ' ')
  say "   $1 ($2, ${3} s): durationMs $(printf '%s' "$stop" | "$JQ" -r '(.clip // .).durationMs // "?"'), sizeBytes $(printf '%s' "$stop" | "$JQ" -r '(.clip // .).sizeBytes // "?"') | downloaded $(stat -c %s "$PRIV/$1.mp4" 2>/dev/null) bytes | ffprobe: ${ff:-none}"
  ffmpeg -v error -i "$PRIV/$1.mp4" -f null - > "$PRIV/$1_decode.log" 2>&1 &&
    say "   $1: decodes to the end with ffmpeg ($(wc -l < "$PRIV/$1_decode.log") error lines)" ||
    say "   FAILED $1: ffmpeg can't decode it"
}
say "$(stamp) 3. manual recordings on the phone hub"
rec clip_sub sub 30
rec clip_main main 30
req GET "/v1/cameras/$cam/recordings" > "$PRIV/recordings.json"
say "   recordings listed by the hub: $("$JQ" -c '[.. | objects | select(has("durationMs")) | {durationMs, sizeBytes}]' "$PRIV/recordings.json" 2>/dev/null)"

service() {
  local s p
  s=$(a shell dumpsys activity services "$PKG/.hub.HubService" | tr -d '\r' | grep -m1 -o 'isForeground=[a-z]*')
  p=$(a shell pidof "$PKG" | tr -d '\r')
  printf 'service %s, app process %s' "${s:-not running}" "${p:-none}"
}
watch_hub() { # minutes label
  local ok=0 n=0 end=$(( $(date +%s) + $1 * 60 ))
  while [ "$(date +%s)" -lt "$end" ]; do
    n=$((n + 1)); [ "$(hub_id)" = "$id" ] && ok=$((ok + 1))
    sleep 20
  done
  say "   $2: the hub answered $ok of $n looks over $1 min; $(service)"
}

# 4. The app in the background.
say "$(stamp) 4. the app in the background for $MIN min"
say "   before: $(service)"
a shell input keyevent KEYCODE_HOME
watch_hub "$MIN" background
probe bg_live_sub sub 15
a shell cmd statusbar expand-notifications; sleep 2
a exec-out screencap -p > "$PRIV/notification_background.png"
a shell cmd statusbar collapse
a shell am start -n "$PKG/.MainActivity" > /dev/null
sleep 3
# The journey ends when this file appears (lifecycle events proved unreliable
# under flutter test on the Moto: it never saw the resume).
a shell run-as "$PKG" touch files/qa_done
for _ in $(seq 1 120); do kill -0 "$jpid" 2>/dev/null || break; sleep 1; done
kill -0 "$jpid" 2>/dev/null && { say "   the journey didn't end: stopped"; kill -TERM -- "-$jpid"; }
wait "$jpid"; code=$?; jpid=
say "   journey exit=$code; $(tail -1 "$PRIV/journey/results.txt")"

# 5. The normal build over the journey's (data kept), opened once; then
# swiped away from Recents.
say "$(stamp) 5. the normal build, opened once, then swiped away for $MIN min"
a install -r "$PRIVROOT/app-normal.apk" > "$PRIV/install.log" 2>&1
a shell am start -W -n "$PKG/.MainActivity" | tr -d '\r' | grep -E 'Status|TotalTime' | sed 's/^/   opened: /' |
  while IFS= read -r l; do say "$l"; done
up=
for _ in $(seq 1 90); do [ "$(hub_id)" = "$id" ] && { up=1; break; }; sleep 1; done
[ -n "$up" ] && say "   the app runs the same hub; $(service)" || say "   FAILED: the same hub isn't back"
sleep 5
a exec-out screencap -p > "$PRIV/normal_open.png"
pid_before=$(a shell pidof "$PKG" | tr -d '\r')
# Recents' first ordinary task is the card in the middle when Recents opens
# from the app. Swipe it up while it's Camstead's (earlier journeys can leave
# empty Camstead tasks behind), never another app's.
top_task() { a shell dumpsys activity recents | tr -d '\r' | grep -m1 -E 'Recent #[0-9]+: Task\{[^ ]+ #[0-9]+ type=standard' |
  grep -oE '[AI]=([0-9]+:)?[a-z0-9_.]+' | sed -E 's/^[AI]=([0-9]+:)?//'; }
swipes=0
a shell input keyevent KEYCODE_APP_SWITCH; sleep 3
a exec-out screencap -p > "$PRIV/recents_before_swipe.png"
while [ "$(top_task)" = "$PKG" ] && [ "$swipes" -lt 4 ]; do
  a shell input swipe 360 900 360 60 200; sleep 3
  swipes=$((swipes + 1))
done
a exec-out screencap -p > "$PRIV/recents_after_swipe.png"
a shell input keyevent KEYCODE_HOME
left=$(a shell dumpsys activity recents | tr -d '\r' | grep -cE "Recent #.*[AI]=([0-9]+:)?$PKG")
[ "$swipes" -gt 0 ] && [ "$left" = 0 ] &&
  say "   swiped away: $swipes Camstead card(s) swiped up in Recents, none left (app process before: $pid_before)" ||
  say "   FAILED swipe: $swipes swipe(s), $left Camstead task(s) left, top task now $(top_task)"
say "   Recents' first app now: $(top_task)"
watch_hub "$MIN" "swiped away"
probe away_live_sub sub 20
probe away_live_main main 15
a shell cmd statusbar expand-notifications; sleep 2
a exec-out screencap -p > "$PRIV/notification_swiped.png"
a shell cmd statusbar collapse

# 6. Cleanup: Use as hub off, the camera removed.
say "$(stamp) 6. cleanup journey: Use as hub off, the camera removed"
journey "$PRIV/cleanup" "$PRIV/cleanup.log" --dart-define=QA_PHASE=cleanup
wait "$jpid"; code=$?; jpid=
sed 's/^/   /' "$PRIV/cleanup/results.txt" | while IFS= read -r l; do say "$l"; done
say "   cleanup journey exit=$code"
sleep 3
lan=$(curl -sk -o /dev/null -w '%{http_code}' --max-time 4 "$API/v1/hub")
say "   afterwards: the phone's LAN address answers HTTP $lan (000: closed); $(service)"
say "$(stamp) done"
