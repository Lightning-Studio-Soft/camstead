#!/bin/bash
# On the build Mac (desktop.sh macos copies it to ~/dev/camstead-desktop-release
# with the sources in src/ and hub/release/mac_signing.sh beside it): the
# macOS app, universal (arm64 and x86_64), with the hub library inside,
# signed, in out/camstead-<version>-macos-universal.dmg. Never ~/dev/camstead
# or the owner's own Rust: the hub library builds with
# ~/dev/camstead-hub-release's Rust (hub/release/mac_build.sh installs it;
# HUB_RELEASE_DIR names another folder with rustup/ and cargo/)
# into this folder's target/, Flutter is FVM's 3.47.5.
#
#   VERSION=0.1.0 BUILD=23 [SIGN_IDENTITY=…] [NOTARY_PROFILE=…] bash mac_build.sh [build|sign|all]
#   build  the hub library, then `flutter build macos` (no keychain: fine over SSH)
#   sign   signs a copy of the build, notarizes it, makes the DMG, signs and
#          notarizes that, prints what it made (default: all, both)
#
# Signing (README.md here, "macOS"):
# - SIGN_IDENTITY="Developer ID Application: … (TEAM)", from SIGN_KEYCHAIN
#   only (default: the login keychain): every framework and
#   library inside, then the app, with the hardened runtime, a secure
#   timestamp and macos/Runner/Release.entitlements (the camera and the
#   microphone, no App Sandbox: ADR 0109); then the DMG.
# - NOTARY_PROFILE=<a notarytool keychain profile> as well: the app is
#   notarized and stapled before it goes in the DMG, then the DMG is.
# - Neither: ad hoc ("-") and without the hardened runtime (see sign()
#   below), which macOS runs only when the app wasn't downloaded in a
#   browser (Gatekeeper rejects it).
# SIGN_IDENTITY needs the login keychain unlocked and its key usable: the
# owner's logged-in session with the screen unlocked (desktop.sh's
# MAC_SESSION=gui) or `security unlock-keychain` over SSH
# (hub/release/README.md, "Signing on the Mac").
set -euo pipefail
PHASE=${1:-all}
case $PHASE in build | sign | all) ;; *) echo "build, sign or all" >&2; exit 2 ;; esac
: "${VERSION:?}" "${BUILD:?}"
DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
REL=${HUB_RELEASE_DIR:-$HOME/dev/camstead-hub-release}
if [ -z "${FLUTTER:-}" ]; then
  if [ -x "$HOME/fvm/versions/3.47.5/bin/flutter" ]; then
    FLUTTER="$HOME/fvm/versions/3.47.5/bin/flutter"
  else
    FLUTTER=$(command -v flutter || true)
  fi
fi
APP="$DIR/src/app"
BUILT="$APP/build/macos/Build/Products/Release/Camstead.app"
DMG="$DIR/out/camstead-$VERSION-macos-universal.dmg"
# Xcode.app unless DEVELOPER_DIR names another (an Xcode update waiting for
# its first launch, Traps: the Mac and Xcode).
export DEVELOPER_DIR=${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}
# shellcheck source-path=SCRIPTDIR source=../../hub/release/mac_signing.sh
. "$DIR/mac_signing.sh"
[ -f "$APP/pubspec.yaml" ] || { echo "no sources in $DIR/src (desktop.sh macos ships them)" >&2; exit 1; }
if [ -n "${NOTARY_PROFILE:-}" ] && [ -z "${SIGN_IDENTITY:-}" ]; then
  echo "NOTARY_PROFILE needs SIGN_IDENTITY: only a Developer ID signature can be notarized" >&2
  exit 2
fi
ID=${SIGN_IDENTITY:--}

build() {
  [ -n "$FLUTTER" ] && [ -x "$FLUTTER" ] || { echo "no Flutter 3.47.5 found (fvm install 3.47.5, or put flutter on PATH)" >&2; exit 1; }
  echo "== the hub library (arm64, x86_64)"
  (
    if [ -x "$REL/cargo/bin/cargo" ]; then
      export RUSTUP_HOME="$REL/rustup" CARGO_HOME="$REL/cargo"
      export PATH="$CARGO_HOME/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
      export RUSTUP_TOOLCHAIN=1.98.1-aarch64-apple-darwin RUSTUP_AUTO_INSTALL=0
    fi
    export CARGO_INCREMENTAL=0 CARGO_TARGET_DIR="$DIR/target" MACOSX_DEPLOYMENT_TARGET=11.0
    command -v cargo > /dev/null || { echo "no cargo found: install rustup 1.98.1 or run hub/release/release.sh macos" >&2; exit 1; }
    cd "$DIR/src/hub"
    for pair in "aarch64-apple-darwin:macos-arm64" "x86_64-apple-darwin:macos-x64"; do
      triple=${pair%%:*}
      dir=${pair##*:}
      # Loaded from the app's Frameworks folder (app/tool/build_native.sh macos).
      RUSTFLAGS="-C link-arg=-Wl,-install_name,@rpath/libcamstead_embed.dylib" \
        cargo build --locked --profile embed -p camstead-embed --target "$triple"
      mkdir -p "$APP/packages/camstead_hub_native/native/$dir"
      cp "$CARGO_TARGET_DIR/$triple/embed/libcamstead_embed.dylib" "$APP/packages/camstead_hub_native/native/$dir/"
    done
  )

  echo "== flutter build macos $VERSION ($BUILD)"
  cd "$APP"
  "$FLUTTER" --version > "$DIR/flutter-version.txt"
  sed -n 1p "$DIR/flutter-version.txt"
  "$FLUTTER" pub get --enforce-lockfile > /dev/null
  "$FLUTTER" build macos --release --dart-define-from-file=env/release.json \
    --build-name="$VERSION" --build-number="$BUILD"
  [ -d "$BUILT/Contents/Frameworks/camstead_embed.framework" ] ||
    { echo "no camstead_embed.framework in the app" >&2; exit 1; }
}

# Ad hoc: no hardened runtime. Under it, library validation refuses an ad
# hoc framework ("mapping process and mapped file (non-platform) have
# different Team IDs"), so the app would stop at launch; Xcode's own ad
# hoc build fails the same way once copied elsewhere. Gatekeeper rejects an
# ad hoc download anyway, and only a notarized build needs the runtime.
sign_code() {
  if [ "$ID" = - ]; then
    codesign --force --sign - "$@"
  else
    sign_with_identity --options runtime --timestamp "$@"
  fi
}

sign() {
  [ -d "$BUILT/Contents/Frameworks/camstead_embed.framework" ] ||
    { echo "no build at $BUILT: run mac_build.sh build" >&2; exit 1; }
  if [ "$ID" = - ]; then
    echo "== no SIGN_IDENTITY: signing ad hoc (Gatekeeper rejects it when downloaded)"
  else
    signing_preflight
  fi
  # A fresh copy to sign: Xcode's own signature stays on the build's.
  local work="$DIR/work"
  rm -rf "$work" && mkdir -p "$work" "$DIR/out"
  ditto "$BUILT" "$work/Camstead.app"
  local app="$work/Camstead.app"
  echo "== signing inside out ($([ "$ID" = - ] && echo "ad hoc" || echo "$ID"))"
  # Code inside the frameworks that isn't a framework's own binary first
  # (nested libraries, helpers), then each framework, then the app with its
  # entitlements.
  while IFS= read -r -d '' f; do
    file -b "$f" | grep -q Mach-O || continue
    name=$(basename "$f")
    case $f in */"$name".framework/Versions/*/"$name" | */"$name".framework/"$name") continue ;; esac
    sign_code "$f"
  done < <(find "$app/Contents/Frameworks" -type f ! -path '*/_CodeSignature/*' -print0)
  for fw in "$app"/Contents/Frameworks/*.framework; do sign_code "$fw"; done
  sign_code --entitlements "$APP/macos/Runner/Release.entitlements" "$app"
  codesign --verify --deep --strict --verbose=2 "$app"
  codesign -dv "$app" 2>&1 | grep -E '^(Identifier|Format|Signature|Authority|TeamIdentifier|Runtime|Timestamp)' || true
  echo "== entitlements"
  codesign -d --entitlements - "$app" 2> /dev/null || true
  echo "== architectures: app $(lipo -archs "$app/Contents/MacOS/Camstead"), hub $(lipo -archs "$app/Contents/Frameworks/camstead_embed.framework/camstead_embed")"
  echo "== minimum macOS $(defaults read "$app/Contents/Info.plist" LSMinimumSystemVersion), version $(defaults read "$app/Contents/Info.plist" CFBundleShortVersionString) ($(defaults read "$app/Contents/Info.plist" CFBundleVersion))"

  if [ -n "${NOTARY_PROFILE:-}" ]; then
    ditto -c -k --keepParent "$app" "$work/Camstead.zip"
    notarize "$work/Camstead.zip" Camstead.app
    rm -f "$work/Camstead.zip"
    xcrun stapler staple "$app"
    xcrun stapler validate "$app"
  fi

  echo "== the DMG"
  local stage="$work/dmg"
  mkdir -p "$stage"
  ditto "$app" "$stage/Camstead.app"
  cp "$DIR/src/LICENSE" "$DIR/src/NOTICE" "$stage/"
  cp -R "$DIR/src/LICENSES" "$stage/LICENSES"
  ln -s /Applications "$stage/Applications"
  rm -f "$DMG"
  hdiutil create -quiet -volname "Camstead" -srcfolder "$stage" -fs HFS+ -format UDZO -imagekey zlib-level=9 -ov "$DMG"
  if [ "$ID" != - ]; then
    sign_with_identity --timestamp "$DMG"
    if [ -n "${NOTARY_PROFILE:-}" ]; then
      notarize "$DMG" "$(basename "$DMG")"
      xcrun stapler staple "$DMG"
      xcrun stapler validate "$DMG"
    fi
  fi
  hdiutil verify -quiet "$DMG" && echo "== hdiutil verify: ok"
  echo "== Gatekeeper on this build (a browser download is judged the same way)"
  spctl -a -vv -t exec "$app" 2>&1 || true
  [ "$ID" = - ] || spctl -a -vv -t open --context context:primary-signature "$DMG" 2>&1 || true
  rm -rf "$work"
  ls -l "$DMG"
  shasum -a 256 "$DMG"
}

case $PHASE in
  build) build ;;
  sign) sign ;;
  all)
    # The keychain first: a locked one fails here, not after the build.
    [ "$ID" = - ] || signing_preflight
    build
    sign
    ;;
esac
