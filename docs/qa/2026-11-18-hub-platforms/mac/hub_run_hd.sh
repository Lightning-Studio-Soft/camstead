#!/bin/bash
# docs/qa/2026-10-18-hub-macos-windows/hub_run.sh plus the HD (main)
# stream and the camera's events (README here, 2026-11-18). Runs on the
# Mac from the port folder, next to target/release/camstead-hub:
#   [CAM_BRAND=onvif] ./hub_run_hd.sh <camera host> [seconds] [event watch seconds]
# After the sub-stream steps of hub_run.sh: an HD snapshot
# (`?stream=main`), 10 s of HD live view in headless Chrome
# (`?soak=main`), then the camera's events (GET /v1/events) read while
# a sub viewer stays connected for <event watch seconds> (60). Nothing
# moves the camera (no PTZ). While it runs the API listens on every
# address, so the caller can reach it from another machine on the LAN.
# What follows is hub_run.sh's own header:
#
# bash 3.2 (macOS's own), curl and Google Chrome; no jq, nothing installed.
#
# The camera's login comes on stdin, two lines (run.sh sends them): the
# user (empty: admin) and the password (empty: a reset camera's factory
# login). From a terminal, CAM_USER and CAM_PASS in the environment.
#
# A fresh hub (data in ./qa/data, --no-cloud) is paired with
# `camstead-hub pair` and POST /v1/pair, adds the Reolink with that login,
# waits for it online, takes a snapshot, keeps a headless Chrome
# viewer on the hub console's `?soak=sub` for 15 s (frames counted by the
# browser), records about <seconds> of sub (10), downloads the clip,
# removes the camera and stops the hub with Ctrl+C (SIGINT). The snapshot
# and the clip show the camera's picture: the caller copies them to a private/
# folder and deletes ./qa.
set -u
DIR=$(cd "$(dirname "$0")" && pwd)
BIN=$DIR/target/release/camstead-hub
CAM=${1:?camera host}
SECS=${2:-10}
WATCH=${3:-60}
if [ ! -t 0 ] && IFS= read -r login_user; then
  CAM_USER=$login_user
  IFS= read -r login_pass || true
  CAM_PASS=$login_pass
fi
CAM_USER=${CAM_USER:-admin}
CAM_PASS=${CAM_PASS-}
QA=$DIR/qa
DATA=$QA/data
OUT=$QA/out
CHROME="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
API=https://127.0.0.1:8443
DEV=127.0.0.1:8181
rm -rf "$QA"
mkdir -p "$DATA" "$OUT"
: > "$OUT/run.txt"
say() { printf '%s\n' "$*" | tee -a "$OUT/run.txt"; }
fail() { say "FAILED: $*"; exit 1; }
hub() { # method path [json]: as the hub's owner
  curl -ksS -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" -H 'content-type: application/json' ${3:+-d "$3"}
}
# A JSON string (no jq here): backslashes and quotes escaped.
json() {
  local s=$1
  s=${s//\\/\\\\}
  s=${s//\"/\\\"}
  printf '"%s"' "$s"
}
field() { grep -o "\"$1\":\"[^\"]*\"" | head -1 | cut -d'"' -f4; }
num() { grep -o "\"$1\":[0-9]*" | head -1 | cut -d: -f2; }
flag() { grep -o "\"$1\":[a-z]*" | head -1 | cut -d: -f2; }
hubpid=""
chromepid=""
cleanup() {
  [ -n "${cam:-}" ] && hub DELETE "/v1/cameras/$cam" > /dev/null 2>&1
  [ -n "$chromepid" ] && kill "$chromepid" 2> /dev/null
  [ -n "$hubpid" ] && kill "$hubpid" 2> /dev/null
}
trap cleanup EXIT

say "machine: $(sw_vers -productName) $(sw_vers -productVersion) $(uname -m)"
say "hub: $("$BIN" --version)"
say "default data dir: $("$BIN" --help | grep -A2 -e '--data-dir' | grep -o 'default: [^]]*')"
"$BIN" --data-dir "$DATA" --no-cloud --dev-http "$DEV" run > "$OUT/hub.log" 2>&1 &
hubpid=$!
up=""
for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && up=1 && break; sleep 0.5; done
[ -n "$up" ] || fail "the API never answered"
say "api: $(curl -sk "$API/v1/hub" | grep -o '"name":"[^"]*"' | head -1), lan $(curl -sk "$API/v1/hub" | grep -o '"lanAddresses":\[[^]]*\]')"

link=$("$BIN" --data-dir "$DATA" pair 2> /dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
[ -n "$link" ] || fail "no pairing link"
code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(hub POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"Port check (macOS)\",\"platform\":\"desktop\"}" | field token)
[ -n "$owner" ] || fail "pairing failed"
say "paired: $(hub GET /v1/devices | grep -o '"role":"[a-z]*"' | head -1)"

# The body (with the password) on curl's stdin, never its command line.
r=$(printf '{"brand":"%s","host":"%s","username":%s,"password":%s,"name":"Port check"}' \
  "${CAM_BRAND:-reolink}" "$CAM" "$(json "$CAM_USER")" "$(json "$CAM_PASS")" |
  curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' -d @-)
cam=$(printf '%s' "$r" | field id)
[ -n "$cam" ] || fail "no camera: $(printf '%s' "$r" | head -c 300)"
status=""
for _ in $(seq 1 120); do
  status=$(hub GET "/v1/cameras/$cam" | field status)
  [ "$status" = online ] && break
  sleep 0.5
done
say "camera: $(hub GET "/v1/cameras/$cam" | field model), status $status"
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

  # HD: the main stream's snapshot and 10 s of live view.
  http=$(curl -ksS -o "$OUT/snapshot_main.jpg" -w '%{http_code} %{content_type} %{size_download}' "$API/v1/cameras/$cam/snapshot?stream=main" -H "Authorization: Bearer $owner")
  say "snapshot HD (stream=main): $http"
  "$CHROME" --headless=new --user-data-dir="$QA/chrome-main" --no-first-run --autoplay-policy=no-user-gesture-required \
    "http://$DEV/?soak=main&seconds=10" > "$OUT/chrome-main.log" 2>&1 &
  chromepid=$!
  for _ in $(seq 1 60); do grep -q '"soak":"main","done":true' "$OUT/hub.log" && break; sleep 1; done
  kill "$chromepid" 2> /dev/null
  wait "$chromepid" 2> /dev/null
  chromepid=""
  last=$(perl -pe 's/\e\[[0-9;]*m//g' "$OUT/hub.log" | grep -oE 'report=[{]"soak":"main",("camera":"[^"]*",)?"second":[^}]*[}]' | tail -1)
  say "live HD (headless Chrome, WebRTC): ${last:-no report}"

  # Events while a viewer is connected: nothing here moves the camera, so
  # only what happens in front of it shows up.
  before=$(hub GET "/v1/events?cameraId=$cam&limit=50" | grep -o '"kind":"[a-z_]*"' | wc -l | tr -d ' ')
  "$CHROME" --headless=new --user-data-dir="$QA/chrome-ev" --no-first-run --autoplay-policy=no-user-gesture-required \
    "http://$DEV/?soak=sub&seconds=$WATCH" > "$OUT/chrome-ev.log" 2>&1 &
  chromepid=$!
  sleep "$WATCH"
  kill "$chromepid" 2> /dev/null
  wait "$chromepid" 2> /dev/null
  chromepid=""
  hub GET "/v1/events?cameraId=$cam&limit=50" > "$OUT/events.json"
  after=$(grep -o '"kind":"[a-z_]*"' "$OUT/events.json" | wc -l | tr -d ' ')
  say "events (${WATCH} s connected): before $before, after $after, kinds $(grep -o '"kind":"[a-z_]*"' "$OUT/events.json" | sort | uniq -c | tr -s ' ' | tr '\n' ' ')"
  say "hub log, alarm/event lines: $(perl -pe 's/\e\[[0-9;]*m//g' "$OUT/hub.log" | grep -ciE 'alarm|motion|event')"
else
  say "live: no Google Chrome, skipped"
fi

sleep 2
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
