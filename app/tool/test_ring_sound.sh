#!/bin/zsh -l
# On the Mac: the ring sound's conversion (ios/Runner/RingSound.swift, ADR
# 0119): trims to 29 s, 16-bit linear PCM CAF, refuses what isn't sound.
#   tool/test_ring_sound.sh
set -euo pipefail
cd "${0:A:h}/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
xcrun swiftc -O -o "$OUT/ring_sound_test" ios/Runner/RingSound.swift ios/RingSoundTests/main.swift
"$OUT/ring_sound_test" "$OUT"
