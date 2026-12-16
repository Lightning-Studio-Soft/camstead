#!/usr/bin/env bash
# Copies this checkout's HEAD to the Windows PC (README here) with git archive:
#   hub   hub and contracts to %USERPROFILE%\camstead-hub-port\src, with
#         2026-11-18's cargo.cmd and hub_checks.ps1 beside it;
#   app   app, hub, contracts, site (a test reads it) and the licence files to %USERPROFILE%\camstead-v1\src,
#         with this folder's .ps1 scripts beside it (the desktop app's build,
#         installer and tests).
# The sources are replaced; builds, toolchains and caches stay.
#   PC=<user>@<windows-host> docs/qa/2026-12-05-v1-final/windows/ship.sh hub|app
set -euo pipefail
PC=${PC:?PC=<user>@<windows-host>}
WHAT=${1:?hub or app}
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(git -C "$HERE" rev-parse --show-toplevel)
quiet() { grep -v "post-quantum\|store now\|openssh.com\|server may" || true; }
tar=$(mktemp)
trap 'rm -f "$tar"' EXIT
case "$WHAT" in
  hub)
    DIR=camstead-hub-port
    git -C "$ROOT" archive --format=tar HEAD hub contracts > "$tar"
    EXTRA=("$ROOT/docs/qa/2026-11-18-hub-platforms/windows/cargo.cmd" "$HERE/hub_checks.ps1")
    ;;
  app)
    DIR=camstead-v1
    git -C "$ROOT" archive --format=tar HEAD app hub contracts site LICENSE NOTICE LICENSES > "$tar"
    EXTRA=("$HERE"/*.ps1)
    ;;
  *) echo "hub or app" >&2; exit 2 ;;
esac
ssh -o BatchMode=yes "$PC" "if not exist \"%USERPROFILE%\\$DIR\" mkdir \"%USERPROFILE%\\$DIR\"" 2>&1 | quiet
scp -q -o BatchMode=yes "$tar" "${EXTRA[@]}" "$PC:$DIR/" 2>&1 | quiet
ssh -o BatchMode=yes "$PC" "cd /d %USERPROFILE%\\$DIR && move /y $(basename "$tar") src.tar > NUL && (if exist src rmdir /s /q src) & mkdir src && tar -xf src.tar -C src && del src.tar && dir /b src" 2>&1 | quiet
echo "shipped $WHAT $(git -C "$ROOT" log -1 --format=%h)"
