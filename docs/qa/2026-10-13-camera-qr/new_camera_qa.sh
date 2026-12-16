#!/usr/bin/env bash
# The new-camera Wi-Fi code on an Android emulator (ADR 0030); README here.
# From the repo root, in `nix develop`, with the hub library built
# (`make -C app native`):
#   docs/qa/2026-10-13-camera-qr/new_camera_qa.sh <emulator serial> <out dir>
# Runs integration_test/new_camera_test.dart (demo mode, test values only),
# then decodes the code on the screenshot and checks its bytes: the tags,
# Latin-1 (é is the one byte 0xE9), and the camera code.
set -uo pipefail
DEVICE=${1:?emulator serial}
OUT=${2:?out dir}
ROOT=$(git rev-parse --show-toplevel)
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
cd "$ROOT/app" || exit 1
tool/capture_shots.sh "$DEVICE" "$OUT" integration_test/new_camera_test.dart > "$OUT/journey.log" 2>&1
code=$?
echo "journey exit=$code" | tee -a "$OUT/results.txt"
[ -f "$OUT/newcam_03_code.png" ] || { echo "no screenshot of the code" | tee -a "$OUT/results.txt"; exit 1; }
want=$(printf '<QR><S>Caf\351 Test</S><P>test-pass-123</P><C>ID42</C></QR>' | od -An -tx1 | tr -d ' \n')
got=$(nix shell nixpkgs#zbar -c zbarimg --raw -q -Sbinary "$OUT/newcam_03_code.png" | od -An -tx1 | tr -d ' \n')
if [ "$got" = "$want" ]; then
  echo "decoded: the documented tags, Latin-1, camera ID42 ($(( ${#got} / 2 )) bytes)" | tee -a "$OUT/results.txt"
else
  echo "MISMATCH: got $got" | tee -a "$OUT/results.txt"
  exit 1
fi
exit $code
