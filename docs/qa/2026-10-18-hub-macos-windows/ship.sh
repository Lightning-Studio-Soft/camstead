#!/usr/bin/env bash
# Copies this checkout's HEAD (hub, contracts and this folder) to the port
# folders on the Mac and the Windows PC with git archive, and puts the run
# scripts and the cargo wrappers next to them (README here). The sources
# are replaced; builds (target/) stay.
#   docs/qa/2026-10-18-hub-macos-windows/ship.sh
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
QA=docs/qa/2026-10-18-hub-macos-windows
WQA='docs\qa\2026-10-18-hub-macos-windows'
MAC=${MAC:?set MAC=user@mac-host}
PC=${PC:?set PC=user@windows-host}
PC_HOME=${PC_HOME:?set PC_HOME=C:/Users/<name>}
quiet() { grep -v "post-quantum\|store now\|openssh.com\|server may" || true; }
tar=$(mktemp)
trap 'rm -f "$tar"' EXIT
git -C "$ROOT" archive --format=tar HEAD hub contracts "$QA" > "$tar"
ssh -o BatchMode=yes "$MAC" "rm -rf ~/camstead-hub-port/src && mkdir -p ~/camstead-hub-port/src && tar -x -C ~/camstead-hub-port/src && cp ~/camstead-hub-port/src/$QA/hub_run.sh ~/camstead-hub-port/src/$QA/mac_cargo.sh ~/camstead-hub-port/" < "$tar"
scp -q -o BatchMode=yes "$tar" "$PC:$PC_HOME/camstead-hub-port/src.tar" 2>&1 | quiet
ssh -o BatchMode=yes "$PC" "cd /d %USERPROFILE%\\camstead-hub-port && (if exist src rmdir /s /q src) & mkdir src && tar -xf src.tar -C src && del src.tar && copy /y src\\$WQA\\hub_run.ps1 . > NUL && copy /y src\\$WQA\\cargo.cmd . > NUL" 2>&1 | quiet
echo "shipped $(git -C "$ROOT" log -1 --format=%h)"
