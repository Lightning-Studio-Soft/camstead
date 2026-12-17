#!/usr/bin/env bash
# "Just left home" on the iOS Simulator (README.md, "Rerun (iOS)"): the app
# last reached the hub at home, goes behind Home, the home network goes away
# while it's suspended, then the doorbell rings. From this Linux machine:
#   MAC=user@host ios/left_home.sh [runs]
set -u
here=$(cd "$(dirname "$0")" && pwd); MAC=${MAC:?set MAC=user@mac-host}
for i in $(seq "${1:-1}"); do
  "$here/tunnels.sh" home > /dev/null
  ssh -o BatchMode=yes "$MAC" 'cd ~/dev/camstead/qa-doorbell && IDLE=25 /usr/bin/python3 ~/dev/camstead/docs/qa/2026-12-17-doorbell/ios/ring_ios.py warm left-home' &
  run=$!
  sleep 20; "$here/tunnels.sh" away > /dev/null   # after launch (10 s) and Home (~6 s), before the ring
  wait $run; sleep 30
done
