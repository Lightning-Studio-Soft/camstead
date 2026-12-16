#!/bin/zsh -l
# On the Mac: the iOS Matter extension's hand-off (ios/Matter, ADR 0102)
# against contracts/fixtures/matter/ and the hub's Matter add request. The
# files that need no MatterSupport (MatterPayload, MatterHandoff, HubLink)
# built for macOS with ios/MatterTests/main.swift; MatterSupport's sheet
# itself only runs on an iPhone.
#   tool/test_matter_extension.sh
set -euo pipefail
cd "${0:A:h}/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
xcrun swiftc -O -o "$OUT/matter_handoff_test" \
  ios/Matter/MatterPayload.swift ios/Matter/MatterHandoff.swift ios/Matter/HubLink.swift \
  ios/MatterTests/main.swift
"$OUT/matter_handoff_test" ../contracts/fixtures
