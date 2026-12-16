#!/usr/bin/env bash
# Inside headless.sh: the Linux release build itself (no test driver).
# 1. Started with a camstead:// link: it opens the pair screen with it.
# 2. Started again with another link while it runs: the second process
#    hands the link over (D-Bus) and exits; the first one shows it.
# 3. (NO_KEYRING=1 for the whole run) "Keyring needed".
# Screens go to <out>/release_*.png, lines to <out>/release.txt.
#   headless.sh <home> docs/qa/2026-10-26-desktop-clients/linux/release_checks.sh <app binary> <out>
set -uo pipefail
app=${1:?the app binary}
out=${2:?out dir}
mkdir -p "$out"
say() { printf '%s\n' "$*" | tee -a "$out/release.txt"; }
: > "$out/release.txt"
# Well-formed links to nowhere (port 9): the pair screen tries each and
# says it can't reach the hub.
k=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA # 32 bytes, base64url
k2=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAE
one="camstead://pair?v=1&h=0192a8f0-0000-7000-8000-00000000aa01&n=Link+one&a=127.0.0.1:9&fp=$k&c=$k&k=$k"
two="camstead://pair?v=1&h=0192a8f0-0000-7000-8000-00000000aa02&n=Link+two&a=127.0.0.1:9&fp=$k&c=$k2&k=$k"
"$app" "$one" > "$out/release_app.log" 2>&1 &
pid=$!
sleep 10
import -window root "$out/release_1_link.png"
say "1. started with a link: $(xwininfo -root -tree | grep -c '"Camstead"') Camstead window(s)"
if [ -n "${NO_KEYRING:-}" ]; then
  kill "$pid" 2>/dev/null
  wait "$pid" 2>/dev/null
  exit 0
fi
start=$(date +%s)
timeout 20 "$app" "$two" > "$out/release_second.log" 2>&1
code=$?
say "2. a second launch with another link exited $code after $(( $(date +%s) - start )) s"
sleep 4
import -window root "$out/release_2_handed_over.png"
say "   Camstead windows now: $(xwininfo -root -tree | grep -c '"Camstead"')"
kill "$pid" 2>/dev/null
wait "$pid" 2>/dev/null
