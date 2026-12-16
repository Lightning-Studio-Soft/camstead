#!/usr/bin/env bash
# The built app started again on live.sh's home (README here), with the
# test cameras running: the build before the fix with no sound server,
# then this branch's with none and with one. Each on its own copy of the
# home, in its own headless session (relaunch.sh). After `live.sh 1` and
# two release bundles in private/bundle-before and private/bundle-fixed:
#   relaunch_all.sh   (in `nix develop .#rust`, from the repository root)
set -uo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
PRIV=$HERE/private
ROOT=$(git -C "$HERE" rev-parse --show-toplevel)
"$HERE/../linux/cameras.sh" "$PRIV/cams" start > /dev/null || exit 1
trap '"$HERE/../linux/cameras.sh" "$PRIV/cams" stop' EXIT
one() { # <name> <bundle> <NO_SOUND value>
  rm -rf "$PRIV/relaunch-$1"; cp -a "$PRIV/live-home" "$PRIV/relaunch-$1"
  echo "== $1 (bundle-$2, NO_SOUND='$3')"
  (cd "$ROOT/app" && env -u PULSE_SERVER NO_SOUND=$3 nix develop "$ROOT#desktop" -c \
    "$ROOT/docs/qa/2026-10-26-desktop-clients/linux/headless.sh" "$PRIV/relaunch-$1" \
    "$HERE/relaunch.sh" "$PRIV/bundle-$2/camstead" "$PRIV/relaunch-$1.png" 30) 2>/dev/null | grep '^RELAUNCH'
  grep -aE 'Fatal error|Check failed|Failed to initialize the ADM|no sound server' "$PRIV/relaunch-$1.log" | head -4
}
one before-no-sound before 1
one fixed-no-sound fixed 1
one fixed-sound fixed ''
