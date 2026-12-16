#!/usr/bin/env bash
# The hub's real run on the Windows PC, from this machine, holding the
# camera lock (README here). The PC only; as the 2026-10-18 run.sh, plus a
# LAN check: while the hub runs, this machine asks its API on the PC's LAN
# address every 5 s (as a phone on the home network would), with the PC's
# SSH port as the control.
#   PC=<user>@<windows-host> PC_LAN=<pc address> \
#     docs/qa/2026-11-18-hub-platforms/windows/run.sh <name> [camera host] [-- hub_run.ps1 options]
# The camera's login comes from ~/.config/camstead/cam.env, sourced inside
# the lock and sent on ssh's stdin, never on a command line. The PC's port
# folder needs ship.sh and a release build first. The run's lines go to
# <name>.txt here (LAN addresses and the Windows account left out); the
# snapshots, the clip and the hub's log show a real home or its addresses,
# so they go to private/<name>/ (gitignored) and are deleted on the PC.
set -uo pipefail
PC=${PC:?PC=<user>@<windows-host>}
PC_LAN=${PC_LAN:?PC_LAN=<the PC LAN address>}
NAME=${1:?name}
shift
CAM=${CAM_HOST:-}
if [ $# -gt 0 ] && [ "$1" != -- ]; then CAM=$1; shift; fi
[ "${1:-}" = -- ] && shift
OPTS="$*"
case "$CAM $OPTS" in
  *-NoCamera*) ;;
  " "*) echo "give the camera host after the name (or CAM_HOST), or -- -NoCamera" >&2; exit 2 ;;
esac
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(git -C "$HERE" rev-parse --show-toplevel)
PRIV=$HERE/private/$NAME
mkdir -p "$PRIV"
rm -f "$PRIV"/*
quiet() { grep -v "post-quantum\|store now\|openssh.com\|server may"; }
run="cd /d %USERPROFILE%\\camstead-hub-port && powershell -NoProfile -ExecutionPolicy Bypass -File hub_run.ps1 $CAM $OPTS"
from=camstead-hub-port/qa/out

# The LAN check, in the background until the run ends.
(
  sleep 8
  while [ ! -e "$PRIV/.done" ]; do
    ctl=closed
    timeout 3 bash -c "echo > /dev/tcp/$PC_LAN/22" 2> /dev/null && ctl=open
    r=$(curl -ksS -m 5 -o /dev/null -w '%{http_code}' "https://$PC_LAN:8443/v1/hub" 2>&1 | tr '\n' ' ')
    echo "$(date +%T) api $r | ssh port $ctl"
    sleep 5
  done
) > "$PRIV/lan.txt" 2>&1 &
lanpid=$!

# One run on the camera at a time (app/tool/lock.sh). The login is read
# inside the lock and goes to ssh's stdin.
"$ROOT/app/tool/lock.sh" camera bash -c '
  set -a; . "$HOME/.config/camstead/cam.env"; set +a
  printf "%s\n%s\n" "$CAM_USER" "$CAM_PASS" | ssh -o BatchMode=yes "$0" "$1"
' "$PC" "$run" 2>&1 | quiet | tee "$PRIV/console.txt"
touch "$PRIV/.done"
wait "$lanpid"
rm -f "$PRIV/.done"
for f in run.txt hub.log hub.err.log clip.mp4 snapshot-sub.jpg snapshot-main.jpg; do
  scp -q -o BatchMode=yes "$PC:$from/$f" "$PRIV/$f" 2>&1 | quiet
done
ssh -o BatchMode=yes "$PC" 'rmdir /s /q %USERPROFILE%\camstead-hub-port\qa' 2>&1 | quiet
cd "$PRIV" || exit 1
probe() { ffprobe -v error -select_streams v:0 -count_packets "$@" 2>&1 | tr '\n' ' '; }
{
  # The Windows account (MACHINE\user), the user folder and LAN addresses are left out.
  sed -E -e 's/[A-Za-z0-9_-]+\\[A-Za-z0-9_.-]+:/<this user>:/g' -e 's/C:\\Users\\[^\\]+/C:\\Users\\<user>/g' \
    -e 's/(192\.168|10\.[0-9]+|100\.[0-9]+)\.[0-9]+\.[0-9]+/<lan>/g' "$PRIV/run.txt"
  [ -f clip.mp4 ] && echo "clip (ffprobe here): $(probe -show_entries stream=codec_name,profile,width,height,nb_read_packets -show_entries format=duration -of compact=p=0 clip.mp4)"
  for s in sub main; do
    [ -f "snapshot-$s.jpg" ] && echo "snapshot $s (ffprobe here): $(probe -show_entries stream=codec_name,width,height -of compact=p=0 "snapshot-$s.jpg")"
  done
  echo "LAN check from this machine (https://<pc lan>:8443/v1/hub; 000 = no answer):"
  sed -E -e "s/^[0-9:]+ //" -e "s/after [0-9]+ milliseconds/after 5 s/" -e "s/(192\.168|10\.[0-9]+)\.[0-9]+\.[0-9]+/<pc lan>/g" lan.txt | sort | uniq -c | sed "s/^ */  /"
} > "$HERE/$NAME.txt"
cat "$HERE/$NAME.txt"
