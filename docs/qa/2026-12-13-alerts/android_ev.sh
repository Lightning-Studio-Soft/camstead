#!/usr/bin/env bash
# A synthetic event on a fake camera of android_hub.sh (README.md):
#   android_ev.sh door|yard person|ring      (RUN=<hub folder>, default ./run)
# The hub alerts on a camera and kind only after 120 s of quiet: this waits
# that long after its own last event (NOWAIT=1 doesn't). A ring is immediate.
case $1 in door) port=18690 ;; yard) port=18680 ;; *) echo "door|yard"; exit 2 ;; esac
R=${RUN:-$PWD/run}
post() { curl -s -X POST --data "$1" "http://127.0.0.1:$port/_fake/event"; }
if [ "$2" = ring ]; then post 'Code=CallNoAnswered;action=Pulse;index=0'; echo " $1 ring"; exit; fi
[ "$2" = person ] || { echo "person|ring"; exit 2; }
last=$(cat "$R/last_$port" 2>/dev/null || echo 0); w=$((last + 125 - $(date +%s)))
[ $w -gt 0 ] && [ -z "$NOWAIT" ] && { echo "waiting ${w}s of quiet"; sleep $w; }
date +%s > "$R/last_$port"
post 'Code=SmartMotionHuman;action=Start;index=0'; sleep 3
post 'Code=SmartMotionHuman;action=Stop;index=0'; echo " $1 person $(date +%T)"
