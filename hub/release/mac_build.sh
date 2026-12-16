#!/bin/bash
# On the build Mac (release.sh macos copies it to ~/dev/camstead-hub-release
# with the sources in src/): the hub for arm64 and x86_64 macOS into bin/.
# Its own Rust in rustup/ and cargo/ in this folder (installed once, with
# both targets), its own target/: the owner's ~/.rustup and ~/.cargo are
# never changed. macOS 11 or newer (MACOSX_DEPLOYMENT_TARGET).
#
#   mac_build.sh [build|sign|all]   (default all)
#   build  Rust, then both binaries into bin/ (no keychain: fine over SSH)
#   sign   with SIGN_IDENTITY="Developer ID Application: … (TEAM)": signs
#          both (hardened runtime, timestamp, identifier com.mycamstead.hub)
#          from SIGN_KEYCHAIN only (default: the login keychain);
#          with NOTARY_PROFILE=<a notarytool keychain profile> as well,
#          notarizes each and asks Gatekeeper. Then prints what it made.
#          Needs the login keychain unlocked and its key usable: the owner's
#          logged-in session with the screen unlocked (release.sh's
#          MAC_SESSION=gui) or `security unlock-keychain` (README.md here,
#          "Signing on the Mac").
set -euo pipefail
PHASE=${1:-all}
case $PHASE in build | sign | all) ;; *) echo "build, sign or all" >&2; exit 2 ;; esac
DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
export RUSTUP_HOME="$DIR/rustup" CARGO_HOME="$DIR/cargo"
export PATH="$CARGO_HOME/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
export RUSTUP_TOOLCHAIN=1.98.1-aarch64-apple-darwin RUSTUP_AUTO_INSTALL=0
export CARGO_TARGET_DIR="$DIR/target" CARGO_INCREMENTAL=0
export MACOSX_DEPLOYMENT_TARGET=11.0
# shellcheck source-path=SCRIPTDIR source=mac_signing.sh
. "$DIR/mac_signing.sh"

build() {
  cd "$DIR"
  if [ ! -x "$CARGO_HOME/bin/cargo" ]; then
    echo "== Rust 1.98.1 into $DIR (rustup-init, minimal, both targets)"
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs -o rustup-init.sh
    sh rustup-init.sh -y --no-modify-path --profile minimal \
      --default-toolchain 1.98.1 --target aarch64-apple-darwin --target x86_64-apple-darwin
    rm -f rustup-init.sh
  fi
  rustc --version
  command -v cmake > /dev/null || { echo "cmake not found (Homebrew)" >&2; exit 1; }
  cd "$DIR/src/hub"
  for pair in "aarch64-apple-darwin arm64" "x86_64-apple-darwin x86_64"; do
    read -r t arch <<< "$pair"
    echo "== cargo build --release --locked -p camstead-hub --target $t"
    cargo build --release --locked -p camstead-hub --target "$t"
    mkdir -p "$DIR/bin/macos-$arch"
    cp "$CARGO_TARGET_DIR/$t/release/camstead-hub" "$DIR/bin/macos-$arch/camstead-hub"
  done
}

sign() {
  cd "$DIR/bin"
  for arch in arm64 x86_64; do
    [ -f "macos-$arch/camstead-hub" ] || { echo "no bin/macos-$arch/camstead-hub: run mac_build.sh build" >&2; exit 1; }
  done
  [ -z "${SIGN_IDENTITY:-}" ] || signing_preflight
  for arch in arm64 x86_64; do
    b="macos-$arch/camstead-hub"
    if [ -n "${SIGN_IDENTITY:-}" ]; then
      sign_with_identity --options runtime --timestamp --identifier com.mycamstead.hub "$b"
    fi
    echo "macos-$arch: $(file -b "$b")"
    echo "macos-$arch: minos $(otool -l "$b" | awk '/LC_BUILD_VERSION/{f=1} f&&/minos/{print $2; exit}')"
    codesign -dv "$b" 2>&1 | grep -E '^(Identifier|Signature|Authority|TeamIdentifier|Runtime|Timestamp)' | sed "s|^|macos-$arch: |" || true
    if [ -n "${SIGN_IDENTITY:-}" ] && [ -n "${NOTARY_PROFILE:-}" ]; then
      ditto -c -k "$b" "macos-$arch/notarize.zip"
      notarize "macos-$arch/notarize.zip" "macos-$arch/camstead-hub"
      rm -f "macos-$arch/notarize.zip"
      # A bare binary can't be stapled: Gatekeeper fetches its ticket.
      echo "macos-$arch: Gatekeeper: $(spctl -a -vv -t exec "$b" 2>&1 | tr '\n' ' ')"
    fi
  done
  echo "macos-arm64 --version: $(./macos-arm64/camstead-hub --version)"
}

case $PHASE in
  build) build ;;
  sign) sign ;;
  all)
    # The keychain first: a locked one fails here, not after the build.
    [ -z "${SIGN_IDENTITY:-}" ] || signing_preflight
    build
    sign
    ;;
esac
