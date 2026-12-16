#!/usr/bin/env bash
# The hub's macOS download on the build Mac, from this machine (README
# here):
#   docs/qa/2026-10-25-hub-downloads-mac/run.sh <out dir> [seconds]
# Needs hub/release/out/<v>/ from `hub/release/release.sh macos sums` (the
# Mac's release folder then holds the same commit's sources, where the two
# fakes are built). Makes the test patterns with ffmpeg here (the Mac has
# none), builds fake_onvif_camera and pattern_rtsp on the Mac with the
# release folder's own Rust, copies everything to a fresh ~/camstead-hub-dl-qa
# there, runs mac_run.sh, brings back its numbers (<out>/mac.txt; the log,
# snapshot and clip to private/, gitignored) and deletes the folder.
# Test patterns only: never the test camera.
set -uo pipefail
OUT=${1:?out dir}
SECS=${2:-10}
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../../.." && pwd)
MAC=${MAC:?set MAC=user@mac-host}
MAC_DIR=${MAC_DIR:-dev/camstead-hub-release}
QA_DIR=camstead-hub-dl-qa
PRIV=$HERE/private
V=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' "$ROOT/hub/Cargo.toml")
D=$ROOT/hub/release/out/$V
TAR=camstead-hub-$V-macos-arm64.tar.gz
SSH=(ssh -o BatchMode=yes)
quiet() { grep -v "post-quantum\|store now\|openssh.com\|server may" || true; }
mkdir -p "$OUT" "$PRIV/patterns"
OUT=$(cd "$OUT" && pwd)
[ -f "$D/$TAR" ] && [ -f "$D/SHA256SUMS" ] || { echo "no $D/$TAR or SHA256SUMS: run hub/release/release.sh macos sums" >&2; exit 1; }

echo "== test patterns (testsrc2, H.264 with an access unit delimiter before each picture)"
nix shell nixpkgs#ffmpeg -c sh -c "
  ffmpeg -nostdin -v error -y -f lavfi -i 'testsrc2=size=1280x720:rate=20' -t 10 -c:v libx264 -preset ultrafast \
    -tune zerolatency -b:v 1500k -g 40 -keyint_min 40 -sc_threshold 0 -x264-params aud=1 -pix_fmt yuv420p '$PRIV/patterns/main.h264' &&
  ffmpeg -nostdin -v error -y -f lavfi -i 'testsrc2=size=640x360:rate=10' -t 10 -c:v libx264 -preset ultrafast \
    -tune zerolatency -b:v 400k -g 10 -keyint_min 10 -sc_threshold 0 -x264-params aud=1 -pix_fmt yuv420p '$PRIV/patterns/sub.h264'" || exit 1

echo "== the fakes, built on the Mac from the release folder's sources"
"${SSH[@]}" "$MAC" "bash -s" <<EOF 2>&1 | quiet | grep -E 'Finished|error|warning: unused' || true
set -e
DIR=\$HOME/$MAC_DIR
export RUSTUP_HOME=\$DIR/rustup CARGO_HOME=\$DIR/cargo
export PATH=\$CARGO_HOME/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin
export RUSTUP_TOOLCHAIN=1.98.1-aarch64-apple-darwin RUSTUP_AUTO_INSTALL=0
export CARGO_TARGET_DIR=\$DIR/target CARGO_INCREMENTAL=0 MACOSX_DEPLOYMENT_TARGET=11.0
cd \$DIR/src/hub
cargo build --release --locked -p camstead-onvif -p camstead-media --example fake_onvif_camera --example pattern_rtsp
rm -rf \$HOME/$QA_DIR && mkdir -p \$HOME/$QA_DIR/dl \$HOME/$QA_DIR/fakes \$HOME/$QA_DIR/patterns
cp \$DIR/target/release/examples/fake_onvif_camera \$DIR/target/release/examples/pattern_rtsp \$HOME/$QA_DIR/fakes/
EOF
scp -q -o BatchMode=yes "$D/$TAR" "$D/SHA256SUMS" "$MAC:$QA_DIR/dl/" 2>&1 | quiet
scp -q -o BatchMode=yes "$PRIV/patterns/main.h264" "$PRIV/patterns/sub.h264" "$MAC:$QA_DIR/patterns/" 2>&1 | quiet
scp -q -o BatchMode=yes "$HERE/mac_run.sh" "$MAC:$QA_DIR/" 2>&1 | quiet

echo "== the run on the Mac"
"${SSH[@]}" "$MAC" "cd $QA_DIR && bash ./mac_run.sh $V $SECS" 2>&1 | quiet
rc=${PIPESTATUS[0]}
scp -q -o BatchMode=yes "$MAC:$QA_DIR/qa/out/run.txt" "$OUT/mac.txt" 2>&1 | quiet
for f in hub.log fake.log pattern.log snapshot.jpg clip.mp4; do
  scp -q -o BatchMode=yes "$MAC:$QA_DIR/qa/out/$f" "$PRIV/$f" 2>&1 | quiet
done
"${SSH[@]}" "$MAC" "rm -rf $QA_DIR" 2>&1 | quiet
if [ -s "$PRIV/clip.mp4" ]; then
  echo "clip (ffprobe here): $(nix shell nixpkgs#ffmpeg -c ffprobe -v error -select_streams v:0 \
    -show_entries stream=codec_name,width,height,nb_frames:format=duration -of csv=p=0 "$PRIV/clip.mp4" | tr '\n' ' ')" |
    tee -a "$OUT/mac.txt"
fi
exit "$rc"
