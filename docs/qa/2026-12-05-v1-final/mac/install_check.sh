#!/bin/bash
# On the Mac (README here): the DMG installed as a person installs it. A
# copy of the DMG marked as a Safari download, mounted, Camstead.app copied
# into ~/Applications (Finder's drag, as ditto), Gatekeeper asked; then
# the user's way past an ad hoc build (System Settings → Privacy & Security
# → Open Anyway, which removes the quarantine: here xattr), the first
# launch with `open` (LaunchServices, as Finder), its windows and its files.
#   install_check.sh <dmg> <out dir>
set -uo pipefail
DMG=${1:?dmg}; OUT=${2:?out dir}
mkdir -p "$OUT" ~/Applications
work=$(mktemp -d); mnt=$work/mnt; mkdir -p "$mnt"
cp "$DMG" "$work/camstead.dmg"
xattr -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;$(uuidgen)" "$work/camstead.dmg"
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mnt" "$work/camstead.dmg" || { echo "mount failed"; exit 1; }
echo "== on the DMG: $(ls "$mnt" | tr '\n' ' ')"
rm -rf ~/Applications/Camstead.app
ditto "$mnt/Camstead.app" ~/Applications/Camstead.app
hdiutil detach -quiet "$mnt"; rm -rf "$work"
app=~/Applications/Camstead.app
echo "== in ~/Applications; quarantine: $(xattr -p com.apple.quarantine "$app" 2>/dev/null | cut -d';' -f1,3 || echo none)"
echo "== Gatekeeper: $(spctl -a -vv -t exec "$app" 2>&1 | tr '\n' ' ')"
echo "== name $(defaults read "$app/Contents/Info.plist" CFBundleName), display $(defaults read "$app/Contents/Info.plist" CFBundleDisplayName 2>/dev/null || echo -), icon $(defaults read "$app/Contents/Info.plist" CFBundleIconFile 2>/dev/null)/$(defaults read "$app/Contents/Info.plist" CFBundleIconName 2>/dev/null), version $(defaults read "$app/Contents/Info.plist" CFBundleShortVersionString), min macOS $(defaults read "$app/Contents/Info.plist" LSMinimumSystemVersion), category $(defaults read "$app/Contents/Info.plist" LSApplicationCategoryType)"
echo "== Local Network: $(defaults read "$app/Contents/Info.plist" NSLocalNetworkUsageDescription 2>/dev/null || echo 'no NSLocalNetworkUsageDescription')"
echo "== Bonjour services: $(plutil -extract NSBonjourServices json -o - "$app/Contents/Info.plist" 2>/dev/null || echo none)"
xattr -dr com.apple.quarantine "$app"
echo "== Open Anyway (quarantine removed); Gatekeeper now: $(spctl -a -vv -t exec "$app" 2>&1 | head -1)"
