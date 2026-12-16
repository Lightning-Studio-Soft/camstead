#!/usr/bin/env bash
# Inside headless.sh: starts the built Linux app, waits, saves the screen,
# and stops it. Its log goes beside the picture.
#   headless.sh <home> docs/qa/2026-10-26-desktop-clients/linux/launch_shot.sh <app binary> <out.png> [seconds]
set -uo pipefail
app=${1:?the app binary}
out=${2:?the picture}
secs=${3:-12}
"$app" > "${out%.png}.log" 2>&1 &
pid=$!
sleep "$secs"
import -window root "$out"
xwininfo -root -tree | grep -i camstead | head -3 >> "${out%.png}.log" || true
kill "$pid" 2>/dev/null
wait "$pid" 2>/dev/null
echo "saved $out"
