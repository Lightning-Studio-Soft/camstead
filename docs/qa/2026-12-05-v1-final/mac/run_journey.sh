#!/usr/bin/env bash
# From this machine (README here): ships the checkout's app to the Mac,
# runs a desktop integration test there (journey.sh: the fake ONVIF camera,
# the window closed and opened again), and plays a phone on the home network
# from here when the test writes Pair a phone's link (phone.py). Results in
# private/<name>/ (gitignored).
#   MAC=<user>@<mac-host> run_journey.sh <name> <test file> [flutter test arguments]
# Needs on the Mac: ~/camstead-v1/fakes (pattern_rtsp, fake_onvif_camera and
# the two patterns) and the hub library under ~/camstead-v1/release (the DMG
# build); see README here.
set -uo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
MAC=${MAC:?set MAC=user@mac-host}
NAME=${1:?name}; TEST=${2:?test file}; shift 2
OUT=$HERE/private/$NAME
SSH=(ssh -o BatchMode=yes "$MAC")
mkdir -p "$OUT"; rm -f "$OUT"/*.log "$OUT"/snapshot.jpg
MAC="$MAC" DEST=camstead-v1/app-src bash "$HERE/../../2026-10-26-desktop-hub/mac/ship.sh" | tail -1
scp -q -o BatchMode=yes "$HERE/journey.sh" "$MAC:camstead-v1/"
"${SSH[@]}" 'set -e; A=~/camstead-v1/app-src/app; N=$A/packages/camstead_hub_native/native
  for d in macos-arm64 macos-x64; do mkdir -p $N/$d; cp ~/camstead-v1/release/src/app/packages/camstead_hub_native/native/$d/libcamstead_embed.dylib $N/$d/; done
  cp $A/env/local.example.json $A/env/qa.json'
# The last run's link would be taken for this one's.
"${SSH[@]}" "rm -rf ~/camstead-v1/out/$NAME"; rm -f "$OUT/link" "$OUT/phone.log"
args=$(printf ' %q' "$@")
"${SSH[@]}" "PATTERN=${PATTERN:-} CAMERA_IP=${CAMERA_IP:-} bash ~/camstead-v1/journey.sh ~/camstead-v1/out/$NAME $TEST$args" > "$OUT/run.log" 2>&1 &
run=$!
# The phone, when the test writes the link.
while kill -0 "$run" 2>/dev/null; do
  if "${SSH[@]}" "test -s ~/camstead-v1/out/$NAME/link"; then
    scp -q -o BatchMode=yes "$MAC:camstead-v1/out/$NAME/link" "$OUT/link"
    nix shell nixpkgs#python3 -c python3 -I "$HERE/phone.py" "$OUT/link" "$OUT" 300 > "$OUT/phone.log" 2>&1
    break
  fi
  sleep 3
done
wait "$run"; rc=$?
rsync -a "$MAC:camstead-v1/out/$NAME/" "$OUT/"
cat "$OUT/run.log" "$OUT/phone.log" "$OUT/host.log" 2>/dev/null
grep CAMSTEAD_RESULT "$OUT/test.log" | sed 's/.*CAMSTEAD_RESULT /  /'
exit $rc
