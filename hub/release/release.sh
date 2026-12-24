#!/usr/bin/env bash
# The hub's downloads, built here and never published (README.md here):
#   hub/release/release.sh linux     Linux x86_64 and arm64 (a Debian bookworm container)
#   hub/release/release.sh image     the Docker image from hub/Dockerfile (amd64), and arm64 from the arm64 binary
#   hub/release/release.sh macos     macOS arm64 and x86_64, built on macOS (MAC=user@mac-host)
#   hub/release/release.sh windows   Windows x86_64, built on Windows (PC=user@windows-host; needs Rust 1.98.1 there)
#   hub/release/release.sh sums      SHA256SUMS and release.json for what is in the version folder
#   hub/release/release.sh package   packs the staged binaries again (after a README change)
#   hub/release/release.sh all       linux, image, macos, sums (Windows only on its own); several steps run in order
# Everything is built from `git archive HEAD` (hub, LICENSE, NOTICE, LICENSES), or
# RELEASE_REF's: commit first, uncommitted changes are left out. Output: hub/release/out/<version>/
# (gitignored); work: hub/release/work/ (sources, cargo caches, targets;
# gitignored, RELEASE_WORK elsewhere). Uploading is the owner's
# (AGENTS.md rule 9).
#
# Options (environment):
#   RELEASE_REF=<commit>  build that commit's sources instead of HEAD's, with
#                         these scripts (give every step the same one)
#   SIGN_IDENTITY=…       macOS: "Developer ID Application: … (TEAM)", signs (hardened runtime)
#   NOTARY_PROFILE=…      macOS: a notarytool keychain profile; notarizes (needs SIGN_IDENTITY)
#   SIGN_KEYCHAIN=<path>  macOS: the one keychain codesign uses (default: the Mac's login
#                         keychain; NOTARY_KEYCHAIN the same for notarytool)
#   SIGN_KEYCHAIN_PASSWORD_FILE=<path on the Mac>  macOS: unlocks SIGN_KEYCHAIN there
#                         (Camstead's signing keychain: signing over SSH)
#   MAC_SESSION=gui       macOS: signs in the owner's logged-in session (a Terminal window
#                         there), where the login keychain is unlocked; default ssh
#   SIGN_METADATA=<file>  Windows: signs with Microsoft's Artifact Signing; the file names
#                         the account and profile (README.md here, "Signing for Windows")
#   PACK_ONLY=1           Windows: signs and packs what the PC built from that commit already
#   INSTALL_RUST=1, SIGN_THUMBPRINT=<sha1>: Windows (README.md here)
#   MAC, MAC_DIR, PC, PC_DIR: where the Mac and PC builds run
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(git -C "$HERE" rev-parse --show-toplevel)
REF=${RELEASE_REF:-HEAD}
COMMIT=$(git -C "$ROOT" rev-parse --verify "$REF^{commit}")
VERSION=$(git -C "$ROOT" show "$COMMIT:hub/Cargo.toml" | sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p')
[ -n "$VERSION" ] || { echo "no version in hub/Cargo.toml" >&2; exit 1; }
OUT=${RELEASE_OUT:-$HERE/out}/$VERSION
WORK=${RELEASE_WORK:-$HERE/work}
# The binaries before packing (not uploaded): the version folder holds only
# what the owner uploads.
STAGE=$WORK/staging/$VERSION
BUILDER=camstead-hub-release-builder:1.98.1
MAC=${MAC:-}
MAC_DIR=${MAC_DIR:-dev/camstead-hub-release}
MAC_SESSION=${MAC_SESSION:-ssh}
PC=${PC:-}
PC_DIR=${PC_DIR:-}
SSH=(ssh -o BatchMode=yes)
export CARGO_INCREMENTAL=0
mkdir -p "$OUT" "$WORK" "$STAGE"
quiet() { grep -v "post-quantum\|store now\|openssh.com\|server may" || true; }
log() { echo "release: $*" >&2; }
case $MAC_SESSION in ssh | gui) ;; *) log "MAC_SESSION is ssh or gui"; exit 2 ;; esac
# shellcheck source-path=SCRIPTDIR source=mac_session.sh
. "$HERE/mac_session.sh"

# The sources of REF (HEAD), with the archives' READMEs in dist/.
src() {
  if [ "$REF" = HEAD ] && [ -n "$(git -C "$ROOT" status --porcelain -- hub LICENSE NOTICE LICENSES ':!hub/release')" ]; then
    log "uncommitted changes in hub/ are not in the build (it is HEAD, ${COMMIT:0:12})"
  fi
  log "sources of ${COMMIT:0:12}, version $VERSION"
  rm -rf "$WORK/src"
  mkdir -p "$WORK/src"
  git -C "$ROOT" archive --format=tar "$COMMIT" hub LICENSE NOTICE LICENSES | tar -x -C "$WORK/src"
  mkdir -p "$WORK/src/dist"
  for os in linux macos windows; do
    "$HERE/readme.sh" "$os" "$VERSION" > "$WORK/src/dist/README-$os.txt"
  done
  echo "$COMMIT" > "$WORK/src/dist/COMMIT"
}

# The sources of REF unless they are there already (one commit per release).
ensure_src() {
  [ "$(cat "$WORK/src/dist/COMMIT" 2>/dev/null)" = "$COMMIT" ] || src
}

# An empty context: the Containerfile copies nothing, and this folder's
# work/ is gigabytes (and changing while another step builds into it).
builder() {
  mkdir -p "$WORK/context"
  docker build -q -t "$BUILDER" -f "$HERE/linux.Containerfile" "$WORK/context" > /dev/null
}

# run_builder <command…>: in the builder, sources at /src, the version
# folder at /out, the unpacked binaries at /staging.
run_builder() {
  mkdir -p "$WORK/target-linux" "$WORK/cargo-registry" "$WORK/cargo-git"
  docker run --rm \
    -v "$WORK/src:/src:ro" -v "$OUT:/out" -v "$STAGE:/staging" -v "$HERE:/release:ro" \
    -v "$WORK/target-linux:/target" \
    -v "$WORK/cargo-registry:/usr/local/cargo/registry" -v "$WORK/cargo-git:/usr/local/cargo/git" \
    -e CARGO_TARGET_DIR=/target -e CARGO_INCREMENTAL=0 \
    -e VERSION="$VERSION" -e COMMIT="$COMMIT" -e SOURCE_DATE_EPOCH="$(git -C "$ROOT" log -1 --format=%ct "$COMMIT")" \
    "$BUILDER" "$@"
}

linux() {
  src
  builder
  run_builder bash /release/linux_build.sh
  run_builder bash /release/package.sh linux-x86_64 linux-arm64
}

# Both saved images carry the one tag camstead-hub:<version> (podman
# writes it as localhost/camstead-hub:<version>), so one compose file
# loads either; here the arm64 one is left as :<version>-arm64.
image() {
  ensure_src
  local labels=(
    --label "org.opencontainers.image.version=$VERSION"
    --label "org.opencontainers.image.revision=$COMMIT"
    --label "org.opencontainers.image.licenses=MPL-2.0"
    --label "org.opencontainers.image.vendor=Lightning Studio LLC"
  )
  # LICENSE, NOTICE and LICENSES/ are outside hub/ (the build context): the named context `legal` (hub/Dockerfile) carries them.
  local legal=$WORK/legal
  rm -rf "$legal" && mkdir -p "$legal"
  cp -r "$WORK/src/LICENSE" "$WORK/src/NOTICE" "$WORK/src/LICENSES" "$legal/"
  log "docker build from hub/Dockerfile (amd64)"
  docker build --iidfile "$WORK/image-amd64.iid" -t "camstead-hub:$VERSION" "${labels[@]}" --build-context "legal=$legal" "$WORK/src/hub"
  docker save "camstead-hub:$VERSION" | gzip -n -9 > "$OUT/camstead-hub-$VERSION-docker-amd64.tar.gz"
  # arm64 without emulation: the cross-built binary on the same distroless
  # runtime (no RUN step), when `linux` built one.
  local bin=$STAGE/linux-arm64/camstead-hub
  if [ -x "$bin" ]; then
    log "docker build (arm64, from the cross-built binary)"
    local ctx=$WORK/image-arm64
    rm -rf "$ctx" && mkdir -p "$ctx"
    cp "$bin" "$ctx/camstead-hub"
    cp -r "$legal" "$ctx/legal"
    docker build --platform linux/arm64 --iidfile "$WORK/image-arm64.iid" -t "camstead-hub:$VERSION" \
      "${labels[@]}" -f "$HERE/image-arm64.Containerfile" "$ctx"
    docker save "camstead-hub:$VERSION" | gzip -n -9 > "$OUT/camstead-hub-$VERSION-docker-arm64.tar.gz"
    docker tag "$(cat "$WORK/image-arm64.iid")" "camstead-hub:$VERSION-arm64"
    docker tag "$(cat "$WORK/image-amd64.iid")" "camstead-hub:$VERSION"
  else
    log "no linux-arm64 binary: run \`release.sh linux\` first for the arm64 image"
  fi
}

# Owner only: SIGN_IDENTITY and NOTARY_PROFILE go to mac_build.sh. The
# login keychain is locked over SSH: MAC_SESSION=gui builds over SSH, then
# signs and notarizes in the owner's session (mac_session.sh; README.md
# here, "Signing on the Mac").
macos() {
  [ -n "$MAC" ] || { log "set MAC=user@mac-host"; exit 2; }
  ensure_src
  log "shipping ${COMMIT:0:12} to $MAC:$MAC_DIR"
  local envs=""
  [ -n "${SIGN_IDENTITY:-}" ] && envs+="SIGN_IDENTITY=$(printf %q "$SIGN_IDENTITY") "
  [ -n "${NOTARY_PROFILE:-}" ] && envs+="NOTARY_PROFILE=$(printf %q "$NOTARY_PROFILE") "
  [ -n "${SIGN_KEYCHAIN:-}" ] && envs+="SIGN_KEYCHAIN=$(printf %q "$SIGN_KEYCHAIN") "
  [ -n "${NOTARY_KEYCHAIN:-}" ] && envs+="NOTARY_KEYCHAIN=$(printf %q "$NOTARY_KEYCHAIN") "
  [ -n "${SIGN_KEYCHAIN_PASSWORD_FILE:-}" ] && envs+="SIGN_KEYCHAIN_PASSWORD_FILE=$(printf %q "$SIGN_KEYCHAIN_PASSWORD_FILE") "
  mac_ssh "mkdir -p $MAC_DIR && rm -rf $MAC_DIR/src && mkdir -p $MAC_DIR/src"
  tar -C "$WORK/src" -cf - . | "${SSH[@]}" "$MAC" "tar -x -C $MAC_DIR/src" 2>&1 | quiet
  scp -q -o BatchMode=yes "$HERE/mac_build.sh" "$HERE/mac_signing.sh" "$MAC:$MAC_DIR/" 2>&1 | quiet
  if [ "$MAC_SESSION" = gui ] && [ -n "${SIGN_IDENTITY:-}" ]; then
    mac_ssh "bash $MAC_DIR/mac_build.sh build"
    mac_gui "camstead-hub-sign-$(date +%Y%m%d-%H%M%S)" "${envs}bash \"\$HOME/$MAC_DIR/mac_build.sh\" sign"
  else
    [ "$MAC_SESSION" = ssh ] || log "MAC_SESSION=gui without SIGN_IDENTITY: nothing needs the keychain, all over SSH"
    mac_ssh "${envs}bash $MAC_DIR/mac_build.sh"
  fi
  for arch in arm64 x86_64; do
    mkdir -p "$STAGE/macos-$arch"
    scp -q -o BatchMode=yes "$MAC:$MAC_DIR/bin/macos-$arch/camstead-hub" "$STAGE/macos-$arch/camstead-hub" 2>&1 | quiet
    chmod 755 "$STAGE/macos-$arch/camstead-hub"
  done
  builder
  run_builder bash /release/package.sh macos-arm64 macos-x86_64
}

# Owner only: INSTALL_RUST=1 lets windows.ps1 install Rust 1.98.1 into
# PC_DIR (nowhere else); SIGN_METADATA or SIGN_THUMBPRINT signs the exe.
windows() {
  [ -n "$PC" ] && [ -n "$PC_DIR" ] || { log "set PC=user@windows-host and PC_DIR=C:/path/to/camstead-hub-release"; exit 2; }
  [ -z "${SIGN_METADATA:-}" ] || [ -f "$SIGN_METADATA" ] || { log "no SIGN_METADATA $SIGN_METADATA"; exit 2; }
  ensure_src
  local flags=""
  [ "${INSTALL_RUST:-}" = 1 ] && flags+=" -InstallRust"
  [ -n "${SIGN_THUMBPRINT:-}" ] && flags+=" -SignThumbprint ${SIGN_THUMBPRINT//[^0-9A-Fa-f]/}"
  "${SSH[@]}" "$PC" "powershell -NoProfile -Command \"New-Item -ItemType Directory -Force '$PC_DIR' | Out-Null\"" 2>&1 | quiet
  if [ "${PACK_ONLY:-}" = 1 ]; then
    flags+=" -PackOnly -Commit $COMMIT"
  else
    log "shipping ${COMMIT:0:12} to $PC:$PC_DIR"
    local tarball=$WORK/src.tar
    tar -C "$WORK/src" -cf "$tarball" .
    scp -q -o BatchMode=yes "$tarball" "$PC:$PC_DIR/" 2>&1 | quiet
    rm -f "$tarball"
  fi
  scp -q -o BatchMode=yes "$HERE/windows.ps1" "$HERE/sign_windows.ps1" "$PC:$PC_DIR/" 2>&1 | quiet
  if [ -n "${SIGN_METADATA:-}" ]; then
    flags+=" -ArtifactSigning"
    scp -q -o BatchMode=yes "$SIGN_METADATA" "$PC:$PC_DIR/windows_signing.json" 2>&1 | quiet
  fi
  "${SSH[@]}" "$PC" "powershell -NoProfile -ExecutionPolicy Bypass -File $PC_DIR/windows.ps1 -Root $PC_DIR$flags" 2>&1 | quiet
  mkdir -p "$STAGE/windows-x86_64"
  scp -q -o BatchMode=yes "$PC:$PC_DIR/bin/camstead-hub.exe" "$STAGE/windows-x86_64/camstead-hub.exe" 2>&1 | quiet
  builder
  run_builder bash /release/package.sh windows-x86_64
}

sums() {
  local built
  built=$(cat "$WORK/src/dist/COMMIT" 2> /dev/null || true)
  if [ -n "$built" ] && [ "$built" != "$COMMIT" ]; then
    log "the last build was ${built:0:12}, not ${COMMIT:0:12}: give sums the same RELEASE_REF"
    exit 1
  fi
  builder
  run_builder bash /release/sums.sh
  cat "$OUT/SHA256SUMS"
}

# Packs again whatever binaries are staged, with READMEs from readme.sh now.
package() {
  [ -d "$WORK/src/hub" ] || { log "no sources: run linux, macos or windows first"; exit 1; }
  for os in linux macos windows; do
    "$HERE/readme.sh" "$os" "$VERSION" > "$WORK/src/dist/README-$os.txt"
  done
  local plats=()
  for p in linux-x86_64 linux-arm64 macos-arm64 macos-x86_64 windows-x86_64; do
    [ -d "$STAGE/$p" ] && plats+=("$p")
  done
  builder
  run_builder bash /release/package.sh "${plats[@]}"
}

# Several steps in one call run in order (`release.sh linux image macos
# sums`); an unknown one stops before anything runs.
[ $# -gt 0 ] || { sed -n '2,9p' "$0" >&2; exit 2; }
for step in "$@"; do
  case $step in
    linux | image | macos | windows | sums | package | all) ;;
    *) echo "unknown step: $step" >&2; sed -n '2,9p' "$0" >&2; exit 2 ;;
  esac
done
for step in "$@"; do
  case $step in
    linux) linux ;;
    image) image ;;
    macos) macos ;;
    windows) windows ;;
    sums) sums ;;
    package) package ;;
    all) linux; image; macos; sums ;;
  esac
done
