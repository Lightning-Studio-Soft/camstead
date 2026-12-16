#!/bin/zsh -l
# A synthetic event on a fake camera of mac_hub.sh (README.md):
#   ev.sh door|yard person|vehicle|motion|ring [seconds held, default 3]
case $1 in door) port=18690 ;; yard) port=18680 ;; *) echo "door|yard"; exit 2 ;; esac
case $2 in
  person) code=SmartMotionHuman ;; vehicle) code=SmartMotionVehicle ;; motion) code=VideoMotion ;;
  ring) curl -s -X POST --data 'Code=CallNoAnswered;action=Pulse;index=0' http://127.0.0.1:$port/_fake/event; echo " $1 ring"; exit 0 ;;
  *) echo "person|vehicle|motion|ring"; exit 2 ;;
esac
# The hub alerts on a camera and kind only after 120 s of quiet (ALERT_QUIET_SECS):
# wait that long after this script's last event.
last=$(cat ~/camstead-qa/qa/run/last_ev_$port 2>/dev/null || echo 0)
wait=$((last + 125 - $(date +%s)))
[ $wait -gt 0 ] && [ -z "$NOWAIT" ] && { echo "waiting ${wait}s of quiet"; sleep $wait; }
date +%s > ~/camstead-qa/qa/run/last_ev_$port
curl -s -X POST --data "Code=$code;action=Start;index=0" http://127.0.0.1:$port/_fake/event
sleep ${3:-3}
curl -s -X POST --data "Code=$code;action=Stop;index=0" http://127.0.0.1:$port/_fake/event
echo " $1 $2"
