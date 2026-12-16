#!/usr/bin/env bash
# Copies this checkout's app/ and contracts/ (tracked and new files, not the
# ignored ones) and app/env/local.json to the Mac's own folder for desktop
# builds, ~/dev/camstead-desktop (never ~/dev/camstead), with rsync. What
# CocoaPods writes there (macos/Podfile*, the workspace, the xcconfigs, the
# project file's Pods lines) stays on the Mac: those files aren't sent over
# a copy that has them (app/agent-notes/builds-and-release.md "Traps: the Mac
# and Xcode").
#   docs/qa/2026-10-26-desktop-clients/mac/ship.sh
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
MAC=${MAC:?set MAC=user@mac-host}
DEST=${DEST:-dev/camstead-desktop}
list=$(mktemp)
trap 'rm -f "$list"' EXIT
git -C "$ROOT" ls-files --cached --others --exclude-standard app contracts > "$list"
[ -f "$ROOT/app/env/local.json" ] && echo app/env/local.json >> "$list"
ssh -o BatchMode=yes "$MAC" "mkdir -p ~/$DEST"
# These only the first time: after `pod install` the Mac's have CocoaPods'
# lines.
if ssh -o BatchMode=yes "$MAC" "test -f ~/$DEST/app/macos/Pods/Manifest.lock"; then
  grep -v -E '^app/macos/(Podfile|Podfile\.lock|Runner\.xcworkspace/|Runner\.xcodeproj/project\.pbxproj|Flutter/Flutter-(Debug|Release)\.xcconfig)' \
    "$list" > "$list.2" && mv "$list.2" "$list"
fi
rsync -a --files-from="$list" "$ROOT/" "$MAC:$DEST/"
echo "shipped $(git -C "$ROOT" log -1 --format=%h) (+ uncommitted) to $MAC:~/$DEST"
