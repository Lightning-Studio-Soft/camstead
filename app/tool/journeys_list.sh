#!/usr/bin/env bash
# The journeys in the build, one `<id> <alone|any>` a line (journeys.sh).
set -uo pipefail
app=$(cd "$(dirname "$0")/.." && pwd)
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
"$app/../docs/qa/2026-10-26-desktop-clients/linux/headless.sh" "$home" \
  "$app/build/linux/x64/debug/bundle/camstead" 2> /dev/null | sed -n 's/^JOURNEY //p'
