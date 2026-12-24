#!/usr/bin/env bash
# The desktop app's downloads, built here and never published (README.md here):
#   app/release/desktop.sh linux     the AppImage, x86_64 (Debian bookworm containers here)
#   app/release/desktop.sh macos     the DMG, universal, built on macOS (MAC=user@mac-host)
#   app/release/desktop.sh windows   the installer, x64, built on Windows (PC=user@windows-host)
#   app/release/desktop.sh sums      SHA256SUMS and release.json for what is in the version folder
#   app/release/desktop.sh all       linux, macos, windows, sums; several steps run in order
# Everything is built from `git archive HEAD` (app, contracts, hub, LICENSE,
# NOTICE, LICENSES), or RELEASE_REF's: commit first, uncommitted changes are left
# out. The version is that commit's app/pubspec.yaml. Each download carries
# the hub library (ADR 0109, the desktop hub), built from the same commit.
# Output: app/release/out/<version>/ (gitignored); work: app/release/work/
# (gitignored, RELEASE_WORK elsewhere). Uploading, signing and notarizing
# are the owner's (AGENTS.md rule 9).
#
# Options (environment):
#   RELEASE_REF=<commit>   build that commit's sources instead of HEAD's, with these
#                          scripts (give every step the same one)
#   ENV_FILE=<file>        the build's dart-defines (default: app/env/prod.example.json at that commit)
#   SIGN_IDENTITY=…        macOS: "Developer ID Application: … (TEAM)", signs with the hardened runtime
#   NOTARY_PROFILE=…       macOS: a notarytool keychain profile; notarizes and staples (needs SIGN_IDENTITY)
#   SIGN_KEYCHAIN=<path>   macOS: the one keychain codesign uses (default: the Mac's login
#                          keychain; NOTARY_KEYCHAIN the same for notarytool)
#   SIGN_KEYCHAIN_PASSWORD_FILE=<path on the Mac>  macOS: unlocks SIGN_KEYCHAIN there
#                          (Camstead's signing keychain: signing over SSH)
#   MAC_SESSION=gui        macOS: signs in the owner's logged-in session (a Terminal window there),
#                          where the login keychain is unlocked; default ssh (hub/release/README.md)
#   SIGN_METADATA=<file>   Windows: signs the app's exe and DLLs, the installer and its uninstaller
#                          with Microsoft's Artifact Signing; the file names the account and
#                          profile (hub/release/README.md "Signing for Windows")
#   PACK_ONLY=1            Windows: signs and packs what the PC built from that commit already
#   SIGN_THUMBPRINT=<sha1> Windows: signs the app's exe and DLLs, the installer and its uninstaller
#   INSTALL_INNO=1         Windows: installs Inno Setup 7.1.0 into the PC's PC_DIR\innosetup (portable)
#   MAC, MAC_DIR, PC, PC_DIR, HUB_RELEASE_PC_DIR: where the Mac and PC builds run
#   MAC_DEVELOPER_DIR=…    macOS: the Xcode to build with (default /Applications/Xcode.app/…)
#   MAC_HUB_RELEASE_DIR=…  macOS: the folder whose rustup/ and cargo/ build the hub library
#                          (default ~/dev/camstead-hub-release)
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(git -C "$HERE" rev-parse --show-toplevel)
REF=${RELEASE_REF:-HEAD}
COMMIT=$(git -C "$ROOT" rev-parse --verify "$REF^{commit}")
PUBSPEC_VERSION=$(git -C "$ROOT" show "$COMMIT:app/pubspec.yaml" | sed -n 's/^version: *\([^ ]*\).*/\1/p')
VERSION=${PUBSPEC_VERSION%%+*}
BUILD=${PUBSPEC_VERSION#*+}
[ -n "$VERSION" ] && [ "$BUILD" != "$PUBSPEC_VERSION" ] || { echo "no version+build in app/pubspec.yaml" >&2; exit 1; }
EPOCH=$(git -C "$ROOT" log -1 --format=%ct "$COMMIT")
OUT=${RELEASE_OUT:-$HERE/out}/$VERSION
WORK=${RELEASE_WORK:-$HERE/work}
HUB_BUILDER=camstead-hub-release-builder:1.98.1
APP_BUILDER=camstead-app-release-builder:3.47.5
MAC=${MAC:-}
MAC_DIR=${MAC_DIR:-dev/camstead-desktop-release}
MAC_SESSION=${MAC_SESSION:-ssh}
PC=${PC:-}
PC_DIR=${PC_DIR:-}
HUB_RELEASE_PC_DIR=${HUB_RELEASE_PC_DIR:-}
SSH=(ssh -o BatchMode=yes)
export CARGO_INCREMENTAL=0
mkdir -p "$OUT" "$WORK"
quiet() { grep -v "post-quantum\|store now\|openssh.com\|server may" || true; }
log() { echo "desktop: $*" >&2; }
case $MAC_SESSION in ssh | gui) ;; *) log "MAC_SESSION is ssh or gui"; exit 2 ;; esac
# shellcheck source-path=SCRIPTDIR source=../../hub/release/mac_session.sh
. "$ROOT/hub/release/mac_session.sh"

# The sources of REF (HEAD), with the build's dart-defines as app/env/release.json.
src() {
  if [ "$REF" = HEAD ] && [ -n "$(git -C "$ROOT" status --porcelain -- app contracts hub LICENSE NOTICE LICENSES ':!app/release')" ]; then
    log "uncommitted changes are not in the build (it is HEAD, ${COMMIT:0:12})"
  fi
  rm -rf "$WORK/src"
  mkdir -p "$WORK/src"
  git -C "$ROOT" archive --format=tar "$COMMIT" app contracts hub LICENSE NOTICE LICENSES | tar -x -C "$WORK/src"
  if [ -n "${ENV_FILE:-}" ]; then
    [ -f "$ENV_FILE" ] || { log "no ENV_FILE $ENV_FILE"; exit 2; }
    cp "$ENV_FILE" "$WORK/src/app/env/release.json"
  else
    cp "$WORK/src/app/env/prod.example.json" "$WORK/src/app/env/release.json"
  fi
  mkdir -p "$WORK/src/dist"
  echo "$COMMIT" > "$WORK/src/dist/COMMIT"
  log "sources of ${COMMIT:0:12}, version $VERSION ($BUILD)"
}

# The sources of REF unless they are there already (one commit per release).
ensure_src() {
  [ "$(cat "$WORK/src/dist/COMMIT" 2> /dev/null)" = "$COMMIT" ] || src
}

# The hub library for Linux x86_64 in the hub's own builder (the same
# glibc floor as its downloads), into the Linux build's copy of the
# sources (work/linux/src: the Mac and the PC get work/src without its
# build output).
linux_hub_library() {
  # An empty context: the Containerfile copies nothing (hub/release/work
  # is gigabytes).
  mkdir -p "$WORK/context"
  docker build -q -t "$HUB_BUILDER" -f "$ROOT/hub/release/linux.Containerfile" "$WORK/context" > /dev/null
  mkdir -p "$WORK/hub-target" "$WORK/cargo-registry" "$WORK/cargo-git"
  local so=/target/x86_64-unknown-linux-gnu/embed/libcamstead_embed.so
  docker run --rm \
    -v "$WORK/src/hub:/src/hub:ro" -v "$WORK/hub-target:/target" \
    -v "$WORK/cargo-registry:/usr/local/cargo/registry" -v "$WORK/cargo-git:/usr/local/cargo/git" \
    -e CARGO_TARGET_DIR=/target -e CARGO_INCREMENTAL=0 -w /src/hub "$HUB_BUILDER" bash -c "
      cargo build --locked --profile embed -p camstead-embed --target x86_64-unknown-linux-gnu &&
      echo \"hub library: \$(file -b $so)\" &&
      echo \"hub library: newest \$(readelf -V $so | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1), \$(readelf -V $so | grep -o 'GLIBCXX_[0-9.]*' | sort -uV | tail -1)\""
  local native=$WORK/linux/src/app/packages/camstead_hub_native/native/linux-x64
  mkdir -p "$native"
  cp "$WORK/hub-target/x86_64-unknown-linux-gnu/embed/libcamstead_embed.so" "$native/"
}

linux() {
  src
  rm -rf "$WORK/linux/src" "$WORK/linux/AppDir"
  mkdir -p "$WORK/linux"
  cp -a "$WORK/src" "$WORK/linux/src"
  linux_hub_library
  # An empty context: the Containerfile copies nothing, and out/ and work/
  # are gigabytes.
  mkdir -p "$WORK/context"
  docker build -q -t "$APP_BUILDER" -f "$HERE/linux.Containerfile" "$WORK/context" > /dev/null
  mkdir -p "$WORK/pub-cache"
  docker run --rm \
    -v "$WORK/linux/src:/src" -v "$OUT:/out" -v "$HERE:/release:ro" -v "$WORK/linux:/work" \
    -v "$WORK/pub-cache:/pub-cache" \
    -e VERSION="$VERSION" -e BUILD="$BUILD" -e SOURCE_DATE_EPOCH="$EPOCH" \
    "$APP_BUILDER" bash /release/linux_build.sh
}

# Owner only: SIGN_IDENTITY and NOTARY_PROFILE go to mac_build.sh. The
# login keychain is locked over SSH: MAC_SESSION=gui builds over SSH, then
# signs, notarizes and makes the DMG in the owner's session
# (hub/release/mac_session.sh; README.md here, "macOS").
macos() {
  [ -n "$MAC" ] || { log "set MAC=user@mac-host"; exit 2; }
  ensure_src
  log "shipping ${COMMIT:0:12} to $MAC:~/$MAC_DIR"
  local envs="VERSION=$VERSION BUILD=$BUILD "
  [ -n "${SIGN_IDENTITY:-}" ] && envs+="SIGN_IDENTITY=$(printf %q "$SIGN_IDENTITY") "
  [ -n "${NOTARY_PROFILE:-}" ] && envs+="NOTARY_PROFILE=$(printf %q "$NOTARY_PROFILE") "
  [ -n "${SIGN_KEYCHAIN:-}" ] && envs+="SIGN_KEYCHAIN=$(printf %q "$SIGN_KEYCHAIN") "
  [ -n "${NOTARY_KEYCHAIN:-}" ] && envs+="NOTARY_KEYCHAIN=$(printf %q "$NOTARY_KEYCHAIN") "
  [ -n "${SIGN_KEYCHAIN_PASSWORD_FILE:-}" ] && envs+="SIGN_KEYCHAIN_PASSWORD_FILE=$(printf %q "$SIGN_KEYCHAIN_PASSWORD_FILE") "
  [ -n "${MAC_DEVELOPER_DIR:-}" ] && envs+="DEVELOPER_DIR=$(printf %q "$MAC_DEVELOPER_DIR") "
  [ -n "${MAC_HUB_RELEASE_DIR:-}" ] && envs+="HUB_RELEASE_DIR=$(printf %q "$MAC_HUB_RELEASE_DIR") "
  mac_ssh "mkdir -p $MAC_DIR && rm -rf $MAC_DIR/src && mkdir -p $MAC_DIR/src"
  tar -C "$WORK/src" -cf - . | "${SSH[@]}" "$MAC" "tar -x -C $MAC_DIR/src" 2>&1 | quiet
  scp -q -o BatchMode=yes "$HERE/mac_build.sh" "$ROOT/hub/release/mac_signing.sh" "$MAC:$MAC_DIR/" 2>&1 | quiet
  # A login shell: Homebrew's CocoaPods and cmake are on its PATH.
  if [ "$MAC_SESSION" = gui ] && [ -n "${SIGN_IDENTITY:-}" ]; then
    mac_ssh "${envs}zsh -lc 'bash ~/$MAC_DIR/mac_build.sh build'"
    mac_gui "camstead-desktop-sign-$(date +%Y%m%d-%H%M%S)" "${envs}zsh -lc 'bash ~/$MAC_DIR/mac_build.sh sign'"
  else
    [ "$MAC_SESSION" = ssh ] || log "MAC_SESSION=gui without SIGN_IDENTITY: nothing needs the keychain, all over SSH"
    mac_ssh "${envs}zsh -lc 'bash ~/$MAC_DIR/mac_build.sh'"
  fi
  local dmg=camstead-$VERSION-macos-universal.dmg
  scp -q -o BatchMode=yes "$MAC:$MAC_DIR/out/$dmg" "$OUT/$dmg" 2>&1 | quiet
  ls -l "$OUT/$dmg"
}

# Owner only: SIGN_METADATA or SIGN_THUMBPRINT signs; INSTALL_INNO=1 lets windows.ps1
# install Inno Setup into PC_DIR\innosetup (nowhere else).
windows() {
  [ -n "$PC" ] && [ -n "$PC_DIR" ] && [ -n "$HUB_RELEASE_PC_DIR" ] || {
    log "set PC=user@windows-host, PC_DIR=C:/path/to/camstead-app-release, and HUB_RELEASE_PC_DIR=C:/path/to/camstead-hub-release"
    exit 2
  }
  [ -z "${SIGN_METADATA:-}" ] || [ -f "$SIGN_METADATA" ] || { log "no SIGN_METADATA $SIGN_METADATA"; exit 2; }
  ensure_src
  local flags=" -Version $VERSION -Build $BUILD -HubRoot $HUB_RELEASE_PC_DIR"
  [ "${INSTALL_INNO:-}" = 1 ] && flags+=" -InstallInno"
  [ -n "${SIGN_THUMBPRINT:-}" ] && flags+=" -SignThumbprint ${SIGN_THUMBPRINT//[^0-9A-Fa-f]/}"
  "${SSH[@]}" "$PC" "powershell -NoProfile -Command \"New-Item -ItemType Directory -Force '$PC_DIR/release' | Out-Null\"" 2>&1 | quiet
  if [ "${PACK_ONLY:-}" = 1 ]; then
    flags+=" -PackOnly -Commit $COMMIT"
  else
    log "shipping ${COMMIT:0:12} to $PC:$PC_DIR"
    local tarball=$WORK/windows-src.tar
    tar -C "$WORK/src" -cf "$tarball" .
    scp -q -o BatchMode=yes "$tarball" "$PC:$PC_DIR/release/src.tar" 2>&1 | quiet
    rm -f "$tarball"
  fi
  scp -q -o BatchMode=yes "$HERE/windows.ps1" "$HERE/windows_pack.ps1" "$HERE/camstead.iss" "$ROOT/hub/release/sign_windows.ps1" "$PC:$PC_DIR/release/" 2>&1 | quiet
  if [ -n "${SIGN_METADATA:-}" ]; then
    flags+=" -ArtifactSigning"
    scp -q -o BatchMode=yes "$SIGN_METADATA" "$PC:$PC_DIR/release/windows_signing.json" 2>&1 | quiet
  fi
  "${SSH[@]}" "$PC" "powershell -NoProfile -ExecutionPolicy Bypass -File $PC_DIR/release/windows.ps1 -Root $PC_DIR$flags" 2>&1 | quiet
  local exe=camstead-$VERSION-windows-x86_64-setup.exe
  scp -q -o BatchMode=yes "$PC:$PC_DIR/release/out/$exe" "$OUT/$exe" 2>&1 | quiet
  ls -l "$OUT/$exe"
}

sums() {
  local built
  built=$(cat "$WORK/src/dist/COMMIT" 2> /dev/null || true)
  if [ -n "$built" ] && [ "$built" != "$COMMIT" ]; then
    log "the last build was ${built:0:12}, not ${COMMIT:0:12}: give sums the same RELEASE_REF"
    exit 1
  fi
  VERSION=$VERSION BUILD=$BUILD COMMIT=$COMMIT SOURCE_DATE_EPOCH=$EPOCH bash "$HERE/sums.sh" "$OUT"
  cat "$OUT/SHA256SUMS"
}

# Several steps in one call run in order (`desktop.sh linux macos sums`);
# an unknown one stops before anything runs.
[ $# -gt 0 ] || { sed -n '2,7p' "$0" >&2; exit 2; }
for step in "$@"; do
  case $step in
    linux | macos | windows | sums | all) ;;
    *) echo "unknown step: $step" >&2; sed -n '2,7p' "$0" >&2; exit 2 ;;
  esac
done
for step in "$@"; do
  case $step in
    linux) linux ;;
    macos) macos ;;
    windows) windows ;;
    sums) sums ;;
    all) linux; macos; windows; sums ;;
  esac
done
