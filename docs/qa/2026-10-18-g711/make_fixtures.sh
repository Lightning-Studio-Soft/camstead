#!/usr/bin/env bash
# The G.711 test fixtures in hub/crates/camstead-media/tests/fixtures/g711/
# and hub/crates/camstead-rtsp/tests/fixtures/g711/ (ADR 0050), from the
# repo root in `nix develop .#rust`:
#   docs/qa/2026-10-18-g711/make_fixtures.sh
#
#   - alaw_codes.s16le, ulaw_codes.s16le (both crates): every byte 0-255
#     decoded by libavcodec (ffmpeg -f alaw / -f mulaw), the levels the
#     hub's G.711 tables and the talk-back encoders are checked against;
#   - pcma_8k.rtp, pcmu_8k.rtp, pcmu_16k.rtp: 2.5 s of a test signal (a
#     440 Hz bed at 0.05, a 100 ms 1 kHz beep at 0.5 every 2 s) in packets
#     of 20, 40 and 20 ms, published
#     by ffmpeg to mediamtx over RTSP and recorded RTP packet by packet by
#     the hub's own client (`cargo run -p camstead-media --example
#     rtp_audio_dump`). Generated, never a camera's sound.
# Ports: RTSP 19254 (RTP 19256, RTCP 19257).
set -euo pipefail
ROOT=$(git rev-parse --show-toplevel)
OUT=$ROOT/hub/crates/camstead-media/tests/fixtures/g711
PRIV=$ROOT/docs/qa/2026-10-18-g711/private/fixtures
RTSP=19254
mkdir -p "$OUT" "$PRIV"
pids=()
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null || true; done; }
trap cleanup EXIT

# Every code, decoded by libavcodec.
for i in $(seq 0 255); do printf "\\$(printf '%03o' "$i")"; done > "$PRIV/codes.bin"
[ "$(wc -c < "$PRIV/codes.bin")" = 256 ] || { echo "codes.bin isn't 256 bytes"; exit 1; }
ffmpeg -loglevel error -y -f alaw -ar 8000 -ac 1 -i "$PRIV/codes.bin" -f s16le "$OUT/alaw_codes.s16le"
ffmpeg -loglevel error -y -f mulaw -ar 8000 -ac 1 -i "$PRIV/codes.bin" -f s16le "$OUT/ulaw_codes.s16le"

# The same levels for the talk-back encoders' test (camstead-rtsp, which
# doesn't depend on the media crate).
TALK=$ROOT/hub/crates/camstead-rtsp/tests/fixtures/g711
mkdir -p "$TALK"
cp "$OUT/alaw_codes.s16le" "$OUT/ulaw_codes.s16le" "$TALK/"

# RTP as the hub's client receives it.
# Its RTP/RTCP ports too: the default 8000/8001 is another QA camera's.
printf 'logLevel: warn\nrtspAddress: :%s\nrtpAddress: :%s\nrtcpAddress: :%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\npaths:\n  all_others:\n' \
  "$RTSP" $((RTSP + 2)) $((RTSP + 3)) > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
publish() { # path codec rate samples-per-packet
  local graph="aevalsrc=exprs=if(lt(mod(t\,2)\,0.1)\,0.5*sin(2*PI*1000*t)\,0.05*sin(2*PI*440*t)):s=$3:c=mono:n=$4"
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "$graph" -c:a "$2" -ar "$3" -ac 1 -f rtsp "rtsp://127.0.0.1:$RTSP/$1" \
    > "$PRIV/ffmpeg-$1.log" 2>&1 &
  pids+=($!)
}
# Packets as cameras send them: 20 ms, 40 ms, 20 ms.
publish pcma_8k pcm_alaw 8000 160
publish pcmu_8k pcm_mulaw 8000 320
publish pcmu_16k pcm_mulaw 16000 320
sleep 2
(cd "$ROOT/hub" && cargo build -q -p camstead-media --example rtp_audio_dump)
for p in pcma_8k pcmu_8k pcmu_16k; do
  "$ROOT/hub/target/debug/examples/rtp_audio_dump" "rtsp://127.0.0.1:$RTSP/$p" "$OUT/$p.rtp" 2.5
done
ls -l "$OUT"
