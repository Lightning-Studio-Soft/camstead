#!/usr/bin/env bash
# Inside headless.sh (README here): the built app started on a home that
# already has this computer as the hub and a camera (live.sh's), as a
# person starts it again: it opens the last camera's live view. After
# <seconds>: the screen, whether it still runs (or how it ended), and the
# sound server's playback streams when there is one.
#   headless.sh <home> relaunch.sh <app binary> <out.png> [seconds]
set -uo pipefail
app=${1:?the app binary}; out=${2:?the picture}; secs=${3:-30}
log=${out%.png}.log
"$app" > "$log" 2>&1 &
pid=$!
for _ in $(seq 1 "$secs"); do kill -0 "$pid" 2>/dev/null || break; sleep 1; done
import -window root "$out"
if kill -0 "$pid" 2>/dev/null; then
  echo "RELAUNCH still running after ${secs} s" >> "$log"
  if [ -S "$XDG_RUNTIME_DIR/pulse/native" ]; then
    pactl list sink-inputs | grep -E 'Sink Input|application.name|Corked|Mute' | sed 's/^/RELAUNCH pulse /' >> "$log"
  fi
  kill "$pid"; wait "$pid" 2>/dev/null
else
  wait "$pid"; echo "RELAUNCH exited with $? before ${secs} s" >> "$log"
fi
grep '^RELAUNCH' "$log"
