#!/usr/bin/env bash
# The hub's real run on the Mac or the Windows PC, from this machine,
# holding the camera lock (README here):
#   CAM_USER=… CAM_PASS=… docs/qa/2026-10-18-hub-macos-windows/run.sh mac|windows <out dir> [camera host] [seconds]
# The camera's login (CAM_USER, default admin; CAM_PASS, default empty: a
# reset camera's factory login) goes to the machine on ssh's stdin, never
# on a command line. The machine's port folder needs a release build
# first (README). The run's numbers go to <out>/<os>.txt; the clip, the
# snapshot and the hub's log
# show a real home or its addresses, so they go to private/<os>/
# (gitignored) and are deleted on the machine afterwards.
set -uo pipefail
OS=${1:?mac or windows}
OUT=${2:?out dir}
CAM=${3:?pass the camera address}
SECS=${4:-10}
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../../.." && pwd)
PRIV=$HERE/private/$OS
mkdir -p "$PRIV" "$OUT"
OUT=$(cd "$OUT" && pwd)
rm -f "$PRIV"/*
quiet() { grep -v "post-quantum\|store now\|openssh.com\|server may"; }
case $OS in
  mac)
    host=${MAC:?set MAC=user@mac-host}
    run="cd ~/camstead-hub-port && ./hub_run.sh $CAM $SECS"
    from=camstead-hub-port/qa/out
    clean='rm -rf ~/camstead-hub-port/qa'
    ;;
  windows)
    host=${PC:?set PC=user@windows-host}
    PC_HOME=${PC_HOME:?set PC_HOME=C:/Users/<name>}
    run="cd /d %USERPROFILE%\\camstead-hub-port && powershell -NoProfile -ExecutionPolicy Bypass -File hub_run.ps1 $CAM $SECS"
    from=$PC_HOME/camstead-hub-port/qa/out
    clean='rmdir /s /q %USERPROFILE%\camstead-hub-port\qa'
    ;;
  *)
    echo "mac or windows" >&2
    exit 2
    ;;
esac
# One run on the camera at a time (app/tool/lock.sh; never two requests at once).
"$ROOT/app/tool/lock.sh" camera ssh -o BatchMode=yes "$host" "$run" < <(printf '%s\n%s\n' "${CAM_USER:-admin}" "${CAM_PASS-}") 2>&1 |
  quiet | tee "$PRIV/console.txt"
for f in run.txt hub.log clip.mp4 snapshot.jpg; do
  scp -q -o BatchMode=yes "$host:$from/$f" "$PRIV/$f" 2>&1 | quiet
done
ssh -o BatchMode=yes "$host" "$clean" 2>&1 | quiet
cd "$PRIV" || exit 1
{
  # The Windows account (MACHINE\user) is left out.
  sed -E 's/[A-Za-z0-9_-]+\\[A-Za-z0-9_.-]+:/<this user>:/g' "$PRIV/run.txt"
  echo "clip (ffprobe here): $(ffprobe -v error -select_streams v:0 -count_packets \
    -show_entries stream=codec_name,profile,width,height,nb_read_packets -show_entries format=duration,format_name \
    -of compact=p=0 clip.mp4 2>&1 | tr '\n' ' ')"
  echo "snapshot (ffprobe here): $(ffprobe -v error -show_entries stream=codec_name,width,height -of compact=p=0 snapshot.jpg 2>&1)"
} > "$OUT/$OS.txt"
cd - > /dev/null
cat "$OUT/$OS.txt"
