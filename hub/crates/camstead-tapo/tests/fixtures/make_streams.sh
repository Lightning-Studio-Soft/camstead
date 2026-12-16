#!/usr/bin/env bash
# The fake Tapo camera's streams: three seconds of ffmpeg's test pattern and
# a 440 Hz tone, H.264 or H.265 with G.711 A-law at 8 kHz, as MPEG-TS.
# ffmpeg writes A-law as private data (stream type 0x06); the fake camera
# sends it as Tapo does (0x90). A keyframe every second, no B-frames (the
# hub passes frames in decode order). Nothing from a camera.
#
#   nix develop .#rust -c hub/crates/camstead-tapo/tests/fixtures/make_streams.sh
set -euo pipefail
cd "$(dirname "$0")"

common=(-hide_banner -loglevel error -y
  -f lavfi -i testsrc2=size=320x180:rate=10
  -f lavfi -i sine=frequency=440:sample_rate=8000
  -t 3 -pix_fmt yuv420p -c:a pcm_alaw -ar 8000 -ac 1 -f mpegts)

ffmpeg "${common[@]}" -c:v libx264 -preset ultrafast -tune zerolatency -g 10 -keyint_min 10 \
  -bsf:v h264_mp4toannexb pattern_h264.ts
ffmpeg "${common[@]}" -c:v libx265 -preset ultrafast \
  -x265-params log-level=error:keyint=10:min-keyint=10:bframes=0:repeat-headers=1 pattern_h265.ts

ls -l pattern_h264.ts pattern_h265.ts
