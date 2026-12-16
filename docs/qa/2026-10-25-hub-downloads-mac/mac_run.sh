#!/bin/bash
# The hub's macOS download for real, on the build Mac (README here). Runs
# in a folder that run.sh fills:
#   dl/        the download (camstead-hub-<v>-macos-arm64.tar.gz, SHA256SUMS)
#   fakes/     fake_onvif_camera and pattern_rtsp, built on this Mac
#   patterns/  main.h264 and sub.h264 (ffmpeg's testsrc2, made by run.sh)
#   ./mac_run.sh <version> [seconds]
# bash 3.2 (macOS's own), curl and Google Chrome; no jq, nothing installed.
#
# Like a user: the archive is marked as a browser's download, checked
# against SHA256SUMS, unpacked with tar; Gatekeeper's verdict is read
# (spctl, no dialog) before and after README.txt's xattr step. Then the
# unpacked hub runs (--no-cloud, data in ./qa/data, the API on :8443),
# pairs with `camstead-hub pair` and POST /v1/pair, adds the fake ONVIF
# camera (a test pattern, never a real camera), waits for it online, takes
# a snapshot, keeps a headless Chrome viewer on the dev console's
# `?soak=sub` for 15 s (WebRTC; the browser counts decoded frames), waits
# for the camera's vehicle event, records <seconds> of sub (10), downloads
# the clip, removes the camera and stops the hub with Ctrl+C (SIGINT).
set -u
DIR=$(cd "$(dirname "$0")" && pwd)
V=${1:?version}
SECS=${2:-10}
NAME=camstead-hub-$V-macos-arm64
QA=$DIR/qa
DATA=$QA/data
OUT=$QA/out
CHROME="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
API=https://127.0.0.1:8443
DEV=127.0.0.1:8181
CAM=127.0.0.1:18095
RTSP=18575
rm -rf "$QA" "$DIR/unpacked"
mkdir -p "$DATA" "$OUT" "$DIR/unpacked"
: > "$OUT/run.txt"
say() { printf '%s\n' "$*" | tee -a "$OUT/run.txt"; }
fail() { say "FAILED: $*"; exit 1; }
hub() { # method path [json]: as the hub's owner
  curl -ksS -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" -H 'content-type: application/json' ${3:+-d "$3"}
}
field() { grep -o "\"$1\":\"[^\"]*\"" | head -1 | cut -d'"' -f4; }
num() { grep -o "\"$1\":[0-9]*" | head -1 | cut -d: -f2; }
flag() { grep -o "\"$1\":[a-z]*" | head -1 | cut -d: -f2; }
pids=""
hubpid=""
chromepid=""
cleanup() {
  [ -n "${cam:-}" ] && hub DELETE "/v1/cameras/$cam" > /dev/null 2>&1
  [ -n "$chromepid" ] && kill "$chromepid" 2> /dev/null
  [ -n "$hubpid" ] && kill "$hubpid" 2> /dev/null
  for p in $pids; do kill "$p" 2> /dev/null; done
}
trap cleanup EXIT

say "machine: $(sw_vers -productName) $(sw_vers -productVersion) $(uname -m)"

# The download, as a browser leaves it.
cd "$DIR/dl" || fail "no dl/"
xattr -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;" "$NAME.tar.gz"
say "checksum: $(grep " $NAME.tar.gz\$" SHA256SUMS | shasum -a 256 -c - 2>&1)"
tar -xzf "$NAME.tar.gz" -C "$DIR/unpacked" || fail "tar"
cd "$DIR/unpacked/$NAME" || fail "no $NAME/ in the archive"
say "archive: $(ls | tr '\n' ' ')"
say "LICENSE: $(head -1 LICENSE | sed 's/^ *//')"
say "README.txt: $(head -1 README.txt)"
BIN=$DIR/unpacked/$NAME/camstead-hub
say "binary: $(file -b "$BIN")"
say "minimum macOS: $(otool -l "$BIN" | awk '/LC_BUILD_VERSION/{f=1} f&&/minos/{print $2; exit}')"
say "signature: $(codesign -dv "$BIN" 2>&1 | grep -E '^Signature' | tr '\n' ' ')"
if xattr -p com.apple.quarantine "$BIN" > /dev/null 2>&1; then
  say "quarantined after tar: yes"
else
  say "quarantined after tar: no"
fi
say "Gatekeeper before README's step: $(spctl -a -vv -t exec "$BIN" 2>&1 | head -1)"
# README.txt: "If macOS says it cannot check it", in this folder:
xattr -d com.apple.quarantine camstead-hub 2> /dev/null
if xattr -p com.apple.quarantine "$BIN" > /dev/null 2>&1; then
  say "quarantine after README's step: still there"
else
  say "quarantine after README's step: gone"
fi
say "hub: $("$BIN" --version)"
say "default data dir: $("$BIN" --help | grep -A2 -e '--data-dir' | grep -o 'default: [^]]*')"

# The test pattern behind the fake ONVIF camera (login camstead / fake-camera-pw).
"$DIR/fakes/pattern_rtsp" "$RTSP" "main=$DIR/patterns/main.h264:20" "sub=$DIR/patterns/sub.h264:10" > "$OUT/pattern.log" 2>&1 &
pids="$pids $!"
"$DIR/fakes/fake_onvif_camera" "$CAM" --rtsp "rtsp://127.0.0.1:$RTSP" --events 10 > "$OUT/fake.log" 2>&1 &
pids="$pids $!"
for _ in $(seq 1 40); do grep -q listening "$OUT/fake.log" && break; sleep 0.25; done
grep -q listening "$OUT/fake.log" || fail "the fake camera didn't start"

"$BIN" --data-dir "$DATA" --no-cloud --dev-http "$DEV" run > "$OUT/hub.log" 2>&1 &
hubpid=$!
up=""
for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && up=1 && break; sleep 0.5; done
[ -n "$up" ] || fail "the API never answered"
say "api: $(curl -sk "$API/v1/hub" | grep -o '"name":"[^"]*"' | head -1)"

link=$("$BIN" --data-dir "$DATA" pair 2> /dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
[ -n "$link" ] || fail "no pairing link"
code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(hub POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"Download check (macOS)\",\"platform\":\"desktop\"}" | field token)
[ -n "$owner" ] || fail "pairing failed"
say "paired: $(hub GET /v1/devices | grep -o '"role":"[a-z]*"' | head -1)"

r=$(hub POST /v1/cameras "{\"brand\":\"onvif\",\"host\":\"$CAM\",\"username\":\"camstead\",\"password\":\"fake-camera-pw\",\"name\":\"Download check\"}")
cam=$(printf '%s' "$r" | field id)
[ -n "$cam" ] || fail "no camera: $(printf '%s' "$r" | head -c 300)"
status=""
for _ in $(seq 1 120); do
  status=$(hub GET "/v1/cameras/$cam" | field status)
  [ "$status" = online ] && break
  sleep 0.5
done
say "camera: $(hub GET "/v1/cameras/$cam" | field model), status $status, streams $(hub GET "/v1/cameras/$cam" | grep -o '"streams":\[[^]]*\]')"
[ "$status" = online ] || fail "the camera never came online"

sleep 2
http=$(curl -ksS -o "$OUT/snapshot.jpg" -w '%{http_code} %{content_type} %{size_download}' "$API/v1/cameras/$cam/snapshot?stream=sub" -H "Authorization: Bearer $owner")
say "snapshot: $http"

if [ -x "$CHROME" ]; then
  "$CHROME" --headless=new --user-data-dir="$QA/chrome" --no-first-run --autoplay-policy=no-user-gesture-required \
    "http://$DEV/?soak=sub&seconds=15" > "$OUT/chrome.log" 2>&1 &
  chromepid=$!
  for _ in $(seq 1 60); do grep -q '"soak":"sub","done":true' "$OUT/hub.log" && break; sleep 1; done
  kill "$chromepid" 2> /dev/null
  wait "$chromepid" 2> /dev/null
  chromepid=""
  # The log colours field names: strip the escapes first.
  last=$(perl -pe 's/\e\[[0-9;]*m//g' "$OUT/hub.log" | grep -oE 'report=[{]"soak":"sub",("camera":"[^"]*",)?"second":[^}]*[}]' | tail -1)
  say "live (headless Chrome, WebRTC): ${last:-no report}"
else
  say "live: no Google Chrome, skipped"
fi

kinds=""
for _ in $(seq 1 30); do
  kinds=$(hub GET "/v1/events?cameraId=$cam&limit=10" | grep -o '"kind":"[a-z]*"' | sort -u | tr '\n' ' ')
  case $kinds in *vehicle*) break ;; esac
  sleep 1
done
say "events: ${kinds:-none}"

r=$(hub POST "/v1/cameras/$cam/recording" '{"stream":"sub"}')
clip=$(printf '%s' "$r" | field id)
[ -n "$clip" ] || fail "no recording: $r"
for _ in $(seq 1 100); do
  [ "$(hub GET "/v1/cameras/$cam/recording" | flag capturing)" = true ] && break
  sleep 0.1
done
sleep "$SECS"
r=$(hub DELETE "/v1/cameras/$cam/recording/$clip")
say "recording: durationMs $(printf '%s' "$r" | num durationMs), sizeBytes $(printf '%s' "$r" | num sizeBytes)"
http=$(curl -ksS -o "$OUT/clip.mp4" -w '%{http_code} %{content_type} %{size_download}' "$API/v1/clips/$clip" -H "Authorization: Bearer $owner")
say "clip download: $http"

hub DELETE "/v1/cameras/$cam" > /dev/null
cam=""
kill -INT "$hubpid"
code=""
for _ in $(seq 1 30); do
  if ! kill -0 "$hubpid" 2> /dev/null; then
    wait "$hubpid"
    code=$?
    break
  fi
  sleep 0.5
done
hubpid=""
say "stop (Ctrl+C): exit ${code:-still running}, $(grep -c 'shutting down' "$OUT/hub.log") \"shutting down\""
say "owner-only: $(stat -f '%Sp %N' "$DATA/hub.db" "$DATA/identity.pk8" "$DATA/tls/key.pem" | sed "s|$DATA/||g" | tr '\n' ' ')"
exit 0
