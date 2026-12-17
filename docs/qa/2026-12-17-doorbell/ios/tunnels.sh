#!/usr/bin/env bash
# The Mac's way to rig.sh's hub and doorbell on this Linux machine (README.md,
# "Rerun (iOS)"). This machine's firewall drops the Mac's connections, so:
#   tunnels.sh home   the doorbell's event port and the hub's API on the Mac's 127.0.0.1
#   tunnels.sh away   the doorbell's event port only: the hub's API never answers
#                     (127.0.0.1 refuses, the LAN address is dropped), like a phone on 5G
#   tunnels.sh off
# MAC=user@host (the Mac). The pids stay in $RUN (rig.sh's folder).
set -u
here=$(cd "$(dirname "$0")/.." && pwd); R=${RUN:-$here/private/run}; mkdir -p "$R"
MAC=${MAC:?set MAC=user@mac-host}
fwd() { # name, port
  ssh -o BatchMode=yes -o ExitOnForwardFailure=yes -o ServerAliveInterval=15 -o ServerAliveCountMax=4 -N \
    -R "127.0.0.1:$2:127.0.0.1:$2" "$MAC" < /dev/null > "$R/tunnel-$1.log" 2>&1 & echo $! > "$R/tunnel-$1.pid"
}
down() { [ -f "$R/tunnel-$1.pid" ] && kill "$(cat "$R/tunnel-$1.pid")" 2>/dev/null; rm -f "$R/tunnel-$1.pid"; }
up() { [ -f "$R/tunnel-$1.pid" ] && kill -0 "$(cat "$R/tunnel-$1.pid")" 2>/dev/null || fwd "$1" "$2"; }
case ${1:-} in
home) up ring 18790; up api 18751 ;;
away) up ring 18790; down api ;;
off) down ring; down api ;;
*) echo "home | away | off"; exit 2 ;;
esac
sleep 1; echo "tunnels: ${1}"
