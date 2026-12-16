#!/bin/bash
# On the Mac, over SSH (README.md in the folder above): the DMG as a user
# gets it from a browser. It mounts the DMG, copies Camstead.app out with
# ditto, marks it quarantined like a Safari download, asks Gatekeeper
# (spctl), checks the signature, the architectures and how the app finds
# its frameworks, then opens a copy without the quarantine for a few
# seconds and lists the frameworks it loaded. Everything happens in a
# temporary folder, which it deletes.
#   scp docs/qa/2026-10-27-desktop-release/mac/check.sh <user>@<mac-host>:dev/camstead-desktop-release/
#   ssh <user>@<mac-host> 'bash dev/camstead-desktop-release/check.sh dev/camstead-desktop-release/out/camstead-<v>-macos-universal.dmg'
set -uo pipefail
dmg=$(cd "$(dirname "${1:?the DMG}")" && pwd)/$(basename "$1")
work=$(mktemp -d)
mnt="$work/mnt"
cleanup() {
  [ -n "${pid:-}" ] && kill "$pid" 2> /dev/null
  hdiutil detach -quiet "$mnt" 2> /dev/null
  rm -rf "$work"
}
trap cleanup EXIT
echo "== $(basename "$dmg"): $(du -h "$dmg" | cut -f1), sha256 $(shasum -a 256 "$dmg" | cut -d' ' -f1)"
echo "== the DMG: $(hdiutil imageinfo "$dmg" | awk -F': ' '/^Format:/{print $2}'), signature: $(codesign -dv "$dmg" 2>&1 | grep -E '^(Authority|Signature)' | head -1 || true)"
spctl -a -vv -t open --context context:primary-signature "$dmg" 2>&1 | sed 's/^/   spctl dmg: /'
# Quarantined like a browser download, then mounted as Finder would.
cp "$dmg" "$work/download.dmg"
xattr -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;$(uuidgen)" "$work/download.dmg"
mkdir -p "$mnt"
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mnt" "$work/download.dmg" || { echo "mount failed"; exit 1; }
echo "== on the DMG: $(ls "$mnt" | tr '\n' ' ')(Applications -> $(readlink "$mnt/Applications"))"
mkdir -p "$work/Applications"
ditto "$mnt/Camstead.app" "$work/Applications/Camstead.app"
app="$work/Applications/Camstead.app"
echo "== copied out; quarantine: $(xattr -p com.apple.quarantine "$app" 2> /dev/null | cut -d';' -f1,3 || echo none)"
echo "== Gatekeeper on the quarantined app:"
spctl -a -vv -t exec "$app" 2>&1 | sed 's/^/   /'
echo "== signature:"
codesign --verify --deep --strict "$app" 2>&1 && echo "   codesign --verify --deep --strict: ok"
codesign -dv "$app" 2>&1 | grep -E '^(Identifier|Format|Signature|TeamIdentifier|Runtime)' | sed 's/^/   /'
echo "== architectures: app $(lipo -archs "$app/Contents/MacOS/Camstead"), hub $(lipo -archs "$app/Contents/Frameworks/camstead_embed.framework/camstead_embed")"
echo "== the hub library: install name $(otool -D "$app/Contents/Frameworks/camstead_embed.framework/camstead_embed" | tail -1), minos $(otool -l "$app/Contents/Frameworks/camstead_embed.framework/camstead_embed" | awk '/LC_BUILD_VERSION/{f=1} f&&/minos/{print $2; exit}')"
echo "== the app's rpaths: $(otool -l "$app/Contents/MacOS/Camstead" | awk '/LC_RPATH/{f=1} f&&/ path /{print $2; f=0}' | tr '\n' ' ')"
# A copy without the quarantine (Gatekeeper would show its dialog on the
# owner's screen and wait), opened the way Finder does.
xattr -dr com.apple.quarantine "$app"
open -n -g "$app" --args
sleep 12
# (ps names /private/var/folders where mktemp said /var/folders.)
pid=$(ps -axo pid=,comm= | awk -v t="$(basename "$work")/Applications/Camstead.app/Contents/MacOS/Camstead" 'index($2, t) {print $1; exit}')
if [ -n "$pid" ]; then
  echo "== running (pid $pid) after 12 s; frameworks it loaded from the app:"
  vmmap -w "$pid" 2> /dev/null | grep -o "$app/Contents/Frameworks/[^ ]*" | sed "s|$app/||" | sort -u | sed 's/^/   /'
  kill "$pid"
  pid=
  sleep 1
else
  echo "== not running after 12 s"
fi
