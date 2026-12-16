#!/usr/bin/env bash
# Copies this checkout's HEAD (hub and contracts, git archive) to the PC's
# port folder, and this folder's cargo.cmd and hub_run.ps1 beside it
# (README here). The PC only: the 2026-10-18 ship.sh also ships to the Mac.
# The sources are replaced; builds (target\) and the toolchain stay.
#   PC=<user>@<windows-host> docs/qa/2026-11-18-hub-platforms/windows/ship.sh
set -euo pipefail
PC=${PC:?PC=<user>@<windows-host>}
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(git -C "$HERE" rev-parse --show-toplevel)
quiet() { grep -v "post-quantum\|store now\|openssh.com\|server may" || true; }
tar=$(mktemp)
trap 'rm -f "$tar"' EXIT
git -C "$ROOT" archive --format=tar HEAD hub contracts > "$tar"
ssh -o BatchMode=yes "$PC" 'if not exist "%USERPROFILE%\camstead-hub-port" mkdir "%USERPROFILE%\camstead-hub-port"' 2>&1 | quiet
scp -q -o BatchMode=yes "$tar" "$HERE/cargo.cmd" "$HERE/hub_run.ps1" "$PC:camstead-hub-port/" 2>&1 | quiet
ssh -o BatchMode=yes "$PC" "cd /d %USERPROFILE%\\camstead-hub-port && move /y $(basename "$tar") src.tar > NUL && (if exist src rmdir /s /q src) & mkdir src && tar -xf src.tar -C src && del src.tar && dir /b src" 2>&1 | quiet
echo "shipped $(git -C "$ROOT" log -1 --format=%h)"
