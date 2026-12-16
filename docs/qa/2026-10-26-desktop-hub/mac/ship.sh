#!/usr/bin/env bash
# Copies this checkout's app/, contracts/ and hub/ (tracked and new files,
# not the ignored ones; hub/release/ left out) and app/env/local.json to a
# Mac folder of its own for the desktop hub (ADR 0109), never
# ~/dev/camstead: the app builds there with the hub library beside it
# (`app/tool/build_native.sh macos` and `ios` build from ../hub). What
# CocoaPods writes there (Podfile*, the workspaces, the xcconfigs, the
# project files' Pods lines) stays on the Mac after the first copy
# (app/agent-notes/builds-and-release.md "Traps: the Mac and Xcode").
#   docs/qa/2026-10-26-desktop-hub/mac/ship.sh        (DEST=dev/camstead-desktop-hub)
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
MAC=${MAC:?set MAC=user@mac-host}
DEST=${DEST:-dev/camstead-desktop-hub}
list=$(mktemp)
trap 'rm -f "$list" "$list.2"' EXIT
git -C "$ROOT" ls-files --cached --others --exclude-standard app contracts hub LICENSE NOTICE |
  grep -v '^hub/release/' > "$list"
[ -f "$ROOT/app/env/local.json" ] && echo app/env/local.json >> "$list"
ssh -o BatchMode=yes "$MAC" "mkdir -p ~/$DEST"
for os in macos ios; do
  if ssh -o BatchMode=yes "$MAC" "test -f ~/$DEST/app/$os/Pods/Manifest.lock"; then
    grep -v -E "^app/$os/(Podfile|Podfile\.lock|Runner\.xcworkspace/|Runner\.xcodeproj/project\.pbxproj|Flutter/(Flutter-)?(Debug|Release)\.xcconfig)" \
      "$list" > "$list.2" && mv "$list.2" "$list"
  fi
done
rsync -a --files-from="$list" "$ROOT/" "$MAC:$DEST/"
echo "shipped $(git -C "$ROOT" log -1 --format=%h) (+ uncommitted) to $MAC:~/$DEST"
