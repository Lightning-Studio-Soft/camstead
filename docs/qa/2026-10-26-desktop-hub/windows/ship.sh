#!/usr/bin/env bash
# Copies this checkout's app/ and contracts/ (tracked and new files), the
# Windows hub library built by `app/tool/build_native.sh windows`
# (packages/camstead_hub_native/native/windows-x64, gitignored) and
# app/env/local.json to the PC's %USERPROFILE%\camstead-app-release\src-hub
# (its own folder: the desktop clients' src stays as it is), with this
# folder's scripts beside it. The SDK (flutter\) and pub-cache\ are shared.
#   docs/qa/2026-10-26-desktop-hub/windows/ship.sh
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
QA=docs/qa/2026-10-26-desktop-hub/windows
PC=${PC:?set PC=user@windows-host}
PC_HOME=${PC_HOME:?set PC_HOME=C:/Users/<name>}
WROOT='%USERPROFILE%\camstead-app-release'
quiet() { grep -v "post-quantum\|store now\|openssh.com\|server may" || true; }
dll=app/packages/camstead_hub_native/native/windows-x64/camstead_embed.dll
[ -f "$ROOT/$dll" ] || { echo "no $dll: app/tool/build_native.sh windows first" >&2; exit 2; }
list=$(mktemp)
tar=$(mktemp)
trap 'rm -f "$list" "$tar"' EXIT
git -C "$ROOT" ls-files --cached --others --exclude-standard app contracts "$QA" > "$list"
echo "$dll" >> "$list"
[ -f "$ROOT/app/env/local.json" ] && echo app/env/local.json >> "$list"
tar -C "$ROOT" -cf "$tar" -T "$list"
scp -q -o BatchMode=yes "$tar" "$PC:$PC_HOME/camstead-app-release/src-hub.tar" 2>&1 | quiet
ssh -o BatchMode=yes "$PC" "cd /d $WROOT && (if exist src-hub rmdir /s /q src-hub) & mkdir src-hub && tar -xf src-hub.tar -C src-hub && del src-hub.tar && copy /y src-hub\\docs\\qa\\2026-10-26-desktop-hub\\windows\\*.ps1 . > NUL" 2>&1 | quiet
echo "shipped $(git -C "$ROOT" log -1 --format=%h) (+ uncommitted) to $PC:$WROOT\\src-hub"
