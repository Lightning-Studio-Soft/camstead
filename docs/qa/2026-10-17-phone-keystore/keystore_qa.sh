#!/usr/bin/env bash
# Camera passwords in Phone only, sealed with the Keystore's key (ADR 0044),
# on an Android emulator. From the repo root, in `nix develop`:
#
#   keystore_qa.sh camera start|stop        the RTSP test camera (mediamtx with
#                                           a login, two ffmpeg test patterns)
#   keystore_qa.sh <device> <out> add       a clean Phone only, the camera added
#   keystore_qa.sh <device> <out> reopen    the app again on the same data
#   keystore_qa.sh <device> <out> lost      after forget-key: asked again
#   keystore_qa.sh <device> <out> forget-key   deletes the Keystore-wrapped key
#   keystore_qa.sh <device> <out> check     only reads the database again
#
# After each app phase it copies the hub's database (hub.db, -wal, -shm) out
# of the app with `run-as` and counts the camera's password in its bytes.
# The password is a fresh made-up test value per run (private/run/password),
# never printed: the results say how many times it was found.
# The emulator reaches the camera at 10.0.2.2:$RTSP.
set -uo pipefail
ROOT=$(git rev-parse --show-toplevel)
HERE=$ROOT/docs/qa/2026-10-17-phone-keystore
PRIV=$HERE/private/run
RTSP=${RTSP:-18954}
APP=com.mycamstead.app
mkdir -p "$PRIV"

if [ "${1:-}" = camera ]; then
  case "${2:-}" in
    start)
      [ -s "$PRIV/password" ] || head -c 12 /dev/urandom | od -An -tx1 | tr -d ' \n' | sed 's/^/csqa-/' > "$PRIV/password"
      pass=$(cat "$PRIV/password")
      cat > "$PRIV/mediamtx.yml" <<EOF
logLevel: warn
rtspAddress: :$RTSP
rtmp: no
hls: no
webrtc: no
srt: no
api: no
authInternalUsers:
  - user: qa
    pass: $pass
    permissions:
      - action: read
      - action: playback
  - user: any
    ips: ['127.0.0.1', '::1']
    permissions:
      - action: publish
paths:
  all_others:
EOF
      (cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
      echo $! > "$PRIV/mediamtx.pid"
      sleep 3
      for spec in "main 1280x720 20 1500 40" "sub 896x512 10 400 10"; do
        set -- $spec
        ffmpeg -loglevel error -re -f lavfi -i "testsrc2=size=$2:rate=$3" -c:v libx264 -preset ultrafast \
          -tune zerolatency -b:v "$4k" -g "$5" -keyint_min "$5" -sc_threshold 0 -pix_fmt yuv420p \
          -f rtsp "rtsp://127.0.0.1:$RTSP/$1" > "$PRIV/ffmpeg-$1.log" 2>&1 &
        echo $! >> "$PRIV/ffmpeg.pid"
      done
      sleep 2
      echo "test camera on rtsp://127.0.0.1:$RTSP/{main,sub} (user qa)"
      ;;
    stop)
      for f in "$PRIV/ffmpeg.pid" "$PRIV/mediamtx.pid"; do
        [ -f "$f" ] && xargs -r kill < "$f" 2>/dev/null
        rm -f "$f"
      done
      pkill -f "mediamtx mediamtx.yml" 2>/dev/null
      echo "test camera stopped"
      ;;
    *) echo "usage: $0 camera start|stop" >&2; exit 2 ;;
  esac
  exit 0
fi

DEVICE=${1:?device}
OUT=${2:?out dir}
PHASE=${3:?phase}
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
pass=$(cat "$PRIV/password" 2>/dev/null) || { echo "start the camera first" >&2; exit 2; }
say() { printf '%s\n' "$*" | tee -a "$OUT/qa.txt"; }

# The hub's database out of the app, and how many times the password is in
# each file's bytes (and in the hub's log, and in logcat).
check() {
  local dir=$PRIV/$1 f n total=0
  mkdir -p "$dir"
  rm -f "$dir"/*
  for f in hub.db hub.db-wal hub.db-shm; do
    adb -s "$DEVICE" exec-out run-as $APP cat "files/phone-hub/$f" > "$dir/$f" 2>/dev/null
    n=$(grep -c -a -F -- "$pass" "$dir/$f")
    total=$((total + n))
    say "$1: $f $(stat -c %s "$dir/$f") bytes, the password found $n time(s)"
  done
  adb -s "$DEVICE" exec-out run-as $APP cat files/phone-hub.log > "$dir/phone-hub.log" 2>/dev/null
  say "$1: phone-hub.log: the password found $(grep -c -a -F -- "$pass" "$dir/phone-hub.log") time(s)"
  grep -a -E "secrets|sealed|key" "$dir/phone-hub.log" | sed 's/^/    /' | tee -a "$OUT/qa.txt"
  adb -s "$DEVICE" logcat -d > "$dir/logcat.txt" 2>/dev/null
  say "$1: logcat: the password found $(grep -c -a -F -- "$pass" "$dir/logcat.txt") time(s)"
  # Sealed values in the cameras table (the cs1: prefix), plain ones not.
  if command -v sqlite3 >/dev/null; then
    cp "$dir/hub.db" "$dir/copy.db"; cp "$dir/hub.db-wal" "$dir/copy.db-wal" 2>/dev/null
    say "$1: cameras.password: $(sqlite3 "$dir/copy.db" "SELECT CASE WHEN password LIKE 'cs1:%' THEN 'sealed (' || length(password) || ' chars)' ELSE 'plain' END FROM cameras" 2>&1 | tr '\n' ' ')"
    rm -f "$dir"/copy.db*
  fi
  adb -s "$DEVICE" shell run-as $APP ls -la no_backup 2>/dev/null | grep -E "phone-hub" | sed 's/^/    no_backup: /' | tee -a "$OUT/qa.txt"
  say "$1: total $total"
}

case "$PHASE" in
  check) check check; exit 0 ;;
  forget-key)
    adb -s "$DEVICE" shell am force-stop $APP
    adb -s "$DEVICE" shell run-as $APP rm -f no_backup/phone-hub.key
    say "forget-key: the wrapped key deleted ($(adb -s "$DEVICE" shell run-as $APP ls no_backup 2>/dev/null | tr '\n' ' '))"
    exit 0
    ;;
  add | reopen | lost) ;;
  *) echo "phase: add, reopen, lost, forget-key or check" >&2; exit 2 ;;
esac

say "== $PHASE ($(date -u +%FT%TZ))"
(cd "$ROOT/app" && TMPDIR=${TMPDIR:-$ROOT/app/build/tmp} tool/capture_shots.sh "$DEVICE" "$OUT" \
  integration_test/phone_keystore_test.dart --no-uninstall \
  --dart-define=PHASE="$PHASE" \
  --dart-define=RTSP_URL="rtsp://10.0.2.2:$RTSP/main" \
  --dart-define=RTSP_SUB="rtsp://10.0.2.2:$RTSP/sub" \
  --dart-define=RTSP_USER=qa \
  --dart-define=RTSP_PASS="$pass") > "$PRIV/$PHASE-flutter.log" 2>&1
status=$?
grep -E "All tests passed|Some tests failed|CAMSTEAD_RESULT|EXCEPTION" "$PRIV/$PHASE-flutter.log" | sed "s/$pass/<password>/g" | tee -a "$OUT/qa.txt"
say "$PHASE: flutter test exit $status"
check "$PHASE"
exit $status
