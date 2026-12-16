#!/bin/bash
# On the Mac, over SSH (README.md here): the signed and notarized downloads
# as a user gets them from a browser. Each file is copied and marked with
# Safari's quarantine first.
# - The DMG: Gatekeeper (`spctl -t open`), its staple, its signature; then
#   mounted, Camstead.app copied out with ditto (still quarantined):
#   Gatekeeper (`spctl -t exec`), the staple, the signature (team, hardened
#   runtime, entitlements) of the app and of every framework; then a copy
#   without the quarantine (Gatekeeper's first-launch question would wait
#   on the screen) opened with `open -n -g` for 12 s, with
#   CFFIXED_USER_HOME in a temporary folder (so it reads no settings,
#   database or keychain items of the Mac's user), and the frameworks it
#   loaded listed; the copy is unregistered from Launch Services after.
# - Each hub archive: unpacked with tar (the quarantine follows), then
#   Gatekeeper, the staple (none: a bare binary can't hold one), the
#   signature; the arm64 binary's --version while still quarantined.
# Everything happens in a temporary folder, which it deletes.
#   scp docs/qa/2026-10-27-mac-signing/check.sh <user>@<mac-host>:dev/camstead-sign/
#   ssh <user>@<mac-host> 'bash dev/camstead-sign/check.sh <dmg> <hub .tar.gz>…'
set -uo pipefail
work=$(mktemp -d)
mnt="$work/mnt"
pid=
lsreg=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
cleanup() {
  [ -n "$pid" ] && kill "$pid" 2> /dev/null
  hdiutil detach -quiet "$mnt" 2> /dev/null
  rm -rf "$work"
}
trap cleanup EXIT
quarantine() {
  xattr -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;$(uuidgen)" "$1"
}
indent() { sed -e "s|$work|<tmp>|g" -e 's/^/   /'; }
signature() {
  codesign -dv --verbose=4 "$1" 2>&1 | grep -E '^(Identifier|Format|Authority|TeamIdentifier|Timestamp|Runtime Version|CodeDirectory)' | indent
}
in_seconds() { perl -e 'alarm shift; exec @ARGV' "$@"; }

dmg_check() {
  local dmg=$1
  echo "== $(basename "$dmg"): $(stat -f %z "$dmg") B, sha256 $(shasum -a 256 "$dmg" | cut -d' ' -f1)"
  cp "$dmg" "$work/download.dmg"
  quarantine "$work/download.dmg"
  echo "== the DMG, quarantined: spctl -a -vv -t open --context context:primary-signature"
  spctl -a -vv -t open --context context:primary-signature "$work/download.dmg" 2>&1 | indent
  echo "== the DMG: stapler validate"
  xcrun stapler validate "$work/download.dmg" 2>&1 | indent
  echo "== the DMG: codesign -dv --verbose=4"
  signature "$work/download.dmg"
  mkdir -p "$mnt"
  hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mnt" "$work/download.dmg" || { echo "mount failed"; return 1; }
  echo "== on the DMG: $(ls "$mnt" | tr '\n' ' ')(Applications -> $(readlink "$mnt/Applications"))"
  mkdir -p "$work/Applications"
  ditto "$mnt/Camstead.app" "$work/Applications/Camstead.app"
  hdiutil detach -quiet "$mnt"
  local app="$work/Applications/Camstead.app"
  echo "== Camstead.app copied out; quarantine: $(xattr -p com.apple.quarantine "$app" 2> /dev/null | cut -d';' -f1,3 || echo none)"
  echo "== the app, quarantined: spctl -a -vv -t exec"
  spctl -a -vv -t exec "$app" 2>&1 | indent
  echo "== the app: stapler validate"
  xcrun stapler validate "$app" 2>&1 | indent
  echo "== the app: codesign --verify --deep --strict"
  codesign --verify --deep --strict "$app" 2>&1 | indent && echo "   ok"
  echo "== the app: codesign -dv --verbose=4"
  signature "$app"
  echo "== the app's entitlements"
  codesign -d --entitlements - --xml "$app" 2> /dev/null | plutil -p - 2>&1 | indent
  echo "== each framework: team, flags"
  for fw in "$app"/Contents/Frameworks/*.framework; do
    printf '   %s: %s, %s\n' "$(basename "$fw")" \
      "$(codesign -dv "$fw" 2>&1 | sed -n 's/^TeamIdentifier=//p')" \
      "$(codesign -dv "$fw" 2>&1 | sed -n 's/^CodeDirectory .*flags=\([^ ]*\).*/flags=\1/p')"
  done
  echo "== architectures: app $(lipo -archs "$app/Contents/MacOS/Camstead"), hub $(lipo -archs "$app/Contents/Frameworks/camstead_embed.framework/camstead_embed")"
  # Opened like Finder does, from a copy without the quarantine, with a
  # home of its own.
  xattr -dr com.apple.quarantine "$app"
  mkdir -p "$work/home"
  open -n -g --env "CFFIXED_USER_HOME=$work/home" "$app"
  sleep 12
  # (ps names /private/var/folders where mktemp said /var/folders.)
  pid=$(ps -axo pid=,comm= | awk -v t="$(basename "$work")/Applications/Camstead.app/Contents/MacOS/Camstead" 'index($2, t) {print $1; exit}')
  if [ -n "$pid" ]; then
    echo "== running (pid $pid) after 12 s; frameworks it loaded from the app:"
    vmmap -w "$pid" 2> /dev/null | grep -o "$app/Contents/Frameworks/[^ ]*" | sed "s|$app/||" | sort -u | grep -v '/Resources/' | indent
    echo "== what it wrote in its own home: $(cd "$work/home" && find . -mindepth 1 -maxdepth 3 | sort | tr '\n' ' ')"
    kill "$pid"
    pid=
    sleep 1
  else
    echo "== not running after 12 s"
  fi
  "$lsreg" -u "$app" 2> /dev/null
}

hub_check() {
  local tgz=$1 name
  name=$(basename "$tgz" .tar.gz)
  echo "== $name.tar.gz: $(stat -f %z "$tgz") B, sha256 $(shasum -a 256 "$tgz" | cut -d' ' -f1)"
  mkdir -p "$work/$name"
  cp "$tgz" "$work/$name.tar.gz"
  quarantine "$work/$name.tar.gz"
  tar -xzf "$work/$name.tar.gz" -C "$work/$name"
  local bin="$work/$name/$name/camstead-hub"
  [ -f "$bin" ] || bin=$(find "$work/$name" -name camstead-hub -type f | head -1)
  echo "== unpacked: $(cd "$(dirname "$bin")" && ls | tr '\n' ' '); quarantine: $(xattr -p com.apple.quarantine "$bin" 2> /dev/null | cut -d';' -f1,3 || echo none)"
  echo "== $(file -b "$bin")"
  echo "== spctl -a -vv -t exec"
  local verdict
  verdict=$(spctl -a -vv -t exec "$bin" 2>&1)
  echo "$verdict" | indent
  echo "== stapler validate"
  xcrun stapler validate "$bin" 2>&1 | indent
  echo "== codesign -dv --verbose=4"
  signature "$bin"
  if [ "$(lipo -archs "$bin")" = arm64 ]; then
    # spctl's exec check answers "does not seem to be an app" for any bare
    # binary, notarized or not: what counts is a Developer ID signature,
    # and running it quarantined (Gatekeeper asks Apple for the ticket).
    # An unsigned one isn't run: Gatekeeper would wait on a dialog on screen.
    # (Read whole, not piped into grep -q: under pipefail its early exit
    # fails the pipe.)
    local signer
    signer=$(codesign -dvv "$bin" 2>&1 || true)
    if [[ $verdict == *accepted* || $signer == *"Authority=Developer ID Application"* ]]; then
      echo "== --version, still quarantined"
      (cd "$(dirname "$bin")" && in_seconds 60 ./camstead-hub --version 2>&1; echo "   exit $?") | indent
    else
      echo "== not run: not signed with a Developer ID"
    fi
  else
    echo "== not run: $(lipo -archs "$bin") (no Rosetta on this Mac)"
  fi
}

sw_vers | tr '\n' ' '
echo
for f in "$@"; do
  case $f in
    *.dmg) dmg_check "$f" ;;
    *.tar.gz) hub_check "$f" ;;
    *) echo "skipped $f" ;;
  esac
  echo
done
