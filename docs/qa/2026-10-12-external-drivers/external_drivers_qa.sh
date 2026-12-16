#!/usr/bin/env bash
# External camera drivers, end to end on this machine (no camera, no phone).
#
#   docs/qa/2026-10-12-external-drivers/external_drivers_qa.sh <out>
#
# Run inside the dev shell (`nix develop .#rust`); mediamtx comes from
# `nix shell nixpkgs#mediamtx`. It:
#   1. serves a test pattern over RTSP (mediamtx + ffmpeg testsrc2);
#   2. runs the driver test kit against the Rust and the Python sample;
#   3. starts a fresh hub with both drivers, pairs a device with curl, and
#      checks adding each camera (by probe, and a wrong password), snapshots,
#      events, clips recorded from the stream, PTZ, the drivers' logs, and
#      the Python driver being killed and coming back.
# It never calls GET /v1/discovery: the built-in Reolink driver would scan
# the home network for real cameras.
# Text results go to <out>/results.txt (and the kit runs to kit_*.txt).
# Ports: RTSP 8564, hub 18443/18555, so it can run next to a dev hub.
set -uo pipefail
OUT=${1:?usage: $0 <out dir>}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
QA=$(cd "$(dirname "$0")" && pwd)
PRIV="$QA/private"
RTSP_PORT=${RTSP_PORT:-8564}
HUB_PORT=${HUB_PORT:-18443}
STREAM="rtsp://127.0.0.1:$RTSP_PORT/qa"
mkdir -p "$OUT" "$PRIV"
OUT=$(cd "$OUT" && pwd)
export TMPDIR=${TMPDIR:-$ROOT/hub/target/tmp} CARGO_INCREMENTAL=0
mkdir -p "$TMPDIR"
pids=()
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done; }
trap cleanup EXIT
say() { printf '%s\n' "$*" | tee -a "$OUT/results.txt"; }
log() { sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -E "$1"; } # hub log lines, colors removed
fails=0
check() { # check <name> <condition…>
  local name=$1; shift
  if "$@"; then say "PASS  $name"; else say "FAIL  $name"; fails=$((fails + 1)); fi
}
: > "$OUT/results.txt"
say "external drivers QA, $(date -u +%FT%TZ), $(cd "$ROOT" && git rev-parse --short HEAD)"

# 1. The camera: a test pattern, no real home. mediamtx writes a key where it runs: private/.
printf 'logLevel: warn\nrtspAddress: :%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\npaths:\n  all_others:\n' "$RTSP_PORT" > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
ffmpeg -loglevel error -re -f lavfi -i testsrc2=size=896x512:rate=10 -c:v libx264 -preset ultrafast \
  -tune zerolatency -g 10 -pix_fmt yuv420p -f rtsp "$STREAM" > "$PRIV/ffmpeg.log" 2>&1 &
pids+=($!)
sleep 2

cd "$ROOT/hub" || exit 1
cargo build -q -p camstead-hub -p camstead-driver-kit || exit 1
cargo build -q -p camstead-driver-sdk --example sample || exit 1
KIT=target/debug/camstead-driver-kit
RUST_SAMPLE=target/debug/examples/sample
PY_SAMPLE=drivers/sample-python/driver.py

# 2. The kit against both samples.
for which in rust python; do
  if [[ $which == rust ]]; then driver=("$RUST_SAMPLE"); else driver=(python3 "$PY_SAMPLE"); fi
  SAMPLE_EVENT_SECONDS=2 "$KIT" --host 127.0.0.1 --username admin --password test-pattern \
    --options "{\"mainUrl\":\"$STREAM\"}" -- "${driver[@]}" > "$OUT/kit_$which.txt" 2>&1
  code=$?
  say "kit vs the $which sample: exit $code, $(tail -1 "$OUT/kit_$which.txt")"
  check "the $which sample passes the kit" test "$code" -eq 0
done

# 3. A fresh hub with both drivers.
DATA="$PRIV/hub-data"
rm -rf "$DATA"
SAMPLE_CAMERAS=127.0.0.1,127.0.0.2 SAMPLE_EVENT_SECONDS=8 \
  target/debug/camstead-hub --data-dir "$DATA" --port "$HUB_PORT" --udp-port $((HUB_PORT + 112)) --no-cloud \
  --driver "$RUST_SAMPLE" --driver "$PY_SAMPLE" run > "$PRIV/hub.log" 2>&1 &
HUB=$!
pids+=($HUB)
API="https://127.0.0.1:$HUB_PORT"
for _ in $(seq 1 100); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.2; done
say "hub: $(grep -c 'external driver started' "$PRIV/hub.log") external drivers started"
log 'external driver started' | sed -E 's/^\S+\s+INFO //' | tee -a "$OUT/results.txt"

code=$(grep -o 'camstead://[^ ]*' "$PRIV/hub.log" | head -1 | sed 's/.*[?&]c=\([^&]*\).*/\1/')
TOKEN=$(curl -sk "$API/v1/pair" -H 'content-type: application/json' \
  -d "{\"code\":\"$code\",\"deviceName\":\"QA\",\"platform\":\"android\"}" | jq -r .token)
check "paired a device" test -n "$TOKEN" -a "$TOKEN" != null
api() { curl -sk -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' "$@"; }

# No GET /v1/discovery here: the built-in Reolink driver would scan the
# home network (port 9000) and reach real cameras. tests/external_driver.rs
# checks the drivers' discovery with no built-in driver.

# No brand given: the hub asks each driver's probe (the samples recognise
# SAMPLE_CAMERAS), so this goes to the Rust sample, which checks the password.
wrong=$(api -X POST "$API/v1/cameras" -d "{\"host\":\"127.0.0.1\",\"username\":\"admin\",\"password\":\"nope-nope\",\"mainUrl\":\"$STREAM\"}")
say "wrong password: $(echo "$wrong" | jq -c .error)"
check "a wrong password is refused" test "$(echo "$wrong" | jq -r .error.code)" = camera_auth_failed

declare -A IDS
for pair in "sample:127.0.0.1" "sample-python:127.0.0.2"; do
  brand=${pair%%:*}; host=${pair#*:}
  cam=$(api -X POST "$API/v1/cameras" -d "{\"host\":\"$host\",\"username\":\"admin\",\"password\":\"test-pattern\",\"brand\":\"$brand\",\"mainUrl\":\"$STREAM\"}")
  IDS[$brand]=$(echo "$cam" | jq -r .id)
  say "added $brand: $(echo "$cam" | jq -c '{name, brand, model, status, streams: [.streams[].id], ptz: .capabilities.ptz, detections: .capabilities.detections}')"
  check "added the $brand camera" test "$(echo "$cam" | jq -r .brand)" = "$brand"
done

status() { api "$API/v1/cameras/$1" | jq -r .status; }
motion() { api "$API/v1/events?cameraId=$1" | jq '[.events[] | select(.kind == "motion")] | length'; }
is_status() { [[ $(status "$1") == "$2" ]]; }
more_motion() { (($(motion "$1") > $2)); }
finished_clips() { api "$API/v1/clips" | jq '[.clips[] | select(.recording == false and .sizeBytes > 0)] | length'; }
has_clips() { (($(finished_clips) > 0)); }
is_jpeg() { file -b "$1" | grep -q JPEG; }
no_password_logged() { ! grep -q 'test-pattern' "$PRIV/hub.log"; }
py_driver() { pgrep -f "python3 .*sample-python/driver.py" | head -1; }
wait_for() { # wait_for <seconds> <command…>: until it succeeds
  local until=$((SECONDS + $1)); shift
  while ((SECONDS < until)); do "$@" && return 0; sleep 0.5; done
  return 1
}
for brand in sample sample-python; do
  id=${IDS[$brand]}
  check "$brand: online" wait_for 20 is_status "$id" online
  check "$brand: its motion became hub events" wait_for 20 more_motion "$id" 0
  say "$brand: $(motion "$id") motion event(s) so far"
  bytes=$(api "$API/v1/cameras/$id/snapshot" -o "$PRIV/snapshot_$brand.jpg" -w '%{http_code} %{size_download}')
  say "$brand: snapshot $bytes ($(file -b "$PRIV/snapshot_$brand.jpg" | cut -d, -f1))"
  check "$brand: snapshot is a JPEG" is_jpeg "$PRIV/snapshot_$brand.jpg"
  ptz=$(api -X POST "$API/v1/cameras/$id/ptz" -d '{"action":"move","direction":"left"}' -o /dev/null -w '%{http_code}')
  check "$brand: PTZ move answered ($ptz)" test "$ptz" = 204
done
sleep 3
streams=$(log 'streaming' | grep -c 'Test pattern/sub')
say "hub log: $streams 'streaming' lines for the cameras' sub streams"
check "the hub pulled both cameras' RTSP streams" test "$streams" -ge 2
say "driver logs in the hub log: $(grep -c 'camstead_extdriver::log' "$PRIV/hub.log") lines, e.g.:"
log 'camstead_extdriver::log' | head -6 | sed 's/^.*camstead_extdriver::log: //' | tee -a "$OUT/results.txt"
check "no camera password in the hub log" no_password_logged

# Clips are recorded from the stream the drivers pointed at.
wait_for 45 has_clips
clips=$(api "$API/v1/clips")
say "clips: $(echo "$clips" | jq -c '[.clips[] | {camera: .cameraId[-6:], durationMs, sizeBytes, kinds, recording}] | .[:4]')"
check "an event clip was recorded from the RTSP stream" has_clips

# The Python driver crashes; the hub starts it again and restores its camera.
py=${IDS[sample-python]}
pid=$(py_driver)
say "killing the Python driver (pid $pid)"
before=$(motion "$py")
kill -9 "$pid"
sleep 0.5
# The hub pulls the video itself, so the camera stays online on its stream
# while the driver restarts (tests/external_driver.rs checks a camera
# without video, which leaves online).
check "its video keeps it online while the driver restarts" is_status "$py" online
check "the hub started it again" wait_for 20 grep -q 'external driver started again' "$PRIV/hub.log"
log 'external driver stopped|started again' | sed -E 's/^\S+\s+(WARN|INFO) //' | tee -a "$OUT/results.txt"
check "its camera is online again" wait_for 30 is_status "$py" online
check "new events after the restart" wait_for 30 more_motion "$py" "$before"
newpid=$(py_driver)
say "new pid $newpid; the Rust sample's camera stayed $(status "${IDS[sample]}")"

# Stop the hub: it shuts its drivers down.
kill -INT "$HUB"
wait "$HUB" 2>/dev/null
sleep 1
left=$(pgrep -f "python3 .*sample-python/driver.py" | wc -l)
check "no driver left running after the hub stopped" test "$left" -eq 0

say "-- $fails failed"
exit $((fails > 0))
