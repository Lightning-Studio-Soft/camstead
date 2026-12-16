#!/usr/bin/env bash
# Copies this checkout's HEAD (app and contracts: the tests read
# contracts/fixtures) to the Windows PC's %USERPROFILE%\camstead-app-release\src
# with git archive, and puts this folder's scripts next to it (README here).
# The sources are replaced, build output in src included; the SDK (flutter\)
# and pub-cache\ stay. The hub isn't sent: the desktop build bundles no hub
# library (packages/camstead_hub_native/hook/build.dart adds none there).
#   docs/qa/2026-10-26-desktop-clients/windows/ship.sh [env file]
# [env file]: sent as src\app\env\local.json (dart-defines, nothing secret);
# without one, build.ps1 copies env\local.example.json (the demo build).
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
QA=docs/qa/2026-10-26-desktop-clients/windows
WQA='docs\qa\2026-10-26-desktop-clients\windows'
PC=${PC:?set PC=user@windows-host}
PC_HOME=${PC_HOME:?set PC_HOME=C:/Users/<name>}
WROOT='%USERPROFILE%\camstead-app-release'
ENV_FILE=${1:-}
quiet() { grep -v "post-quantum\|store now\|openssh.com\|server may" || true; }
if [ -n "$ENV_FILE" ] && [ ! -f "$ENV_FILE" ]; then
  echo "no env file $ENV_FILE" >&2
  exit 2
fi
tar=$(mktemp)
trap 'rm -f "$tar"' EXIT
git -C "$ROOT" archive --format=tar HEAD app contracts "$QA" > "$tar"
scp -q -o BatchMode=yes "$tar" "$PC:$PC_HOME/camstead-app-release/src.tar" 2>&1 | quiet
ssh -o BatchMode=yes "$PC" "cd /d $WROOT && (if exist src rmdir /s /q src) & mkdir src && tar -xf src.tar -C src && del src.tar && copy /y src\\$WQA\\flutter.cmd . > NUL && copy /y src\\$WQA\\build.ps1 . > NUL && copy /y src\\$WQA\\setup.ps1 . > NUL" 2>&1 | quiet
if [ -n "$ENV_FILE" ]; then
  scp -q -o BatchMode=yes "$ENV_FILE" "$PC:$PC_HOME/camstead-app-release/src/app/env/local.json" 2>&1 | quiet
fi
echo "shipped $(git -C "$ROOT" log -1 --format=%h)"
