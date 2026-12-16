#!/usr/bin/env bash
# QA screenshots of every page: desktop (1280 wide) and phone (390 wide), in
# light and dark, from the built site served locally. Usage: shots.sh <out dir>
# PAGES="plus plus/done" takes only those pages (`make shots PAGES=…`).
set -euo pipefail
cd "$(dirname "$0")/.."
out=$1
mkdir -p "$out"
pnpm exec vite preview --port 4173 --strictPort > /dev/null 2>&1 &
server=$!
trap 'kill $server 2>/dev/null' EXIT
for _ in $(seq 1 50); do curl -sf -o /dev/null http://localhost:4173/ && break; sleep 0.2; done

# page  desktop-height  phone-height
pages=("index 5200 9400" "hub 5500 8600" "download 3000 4900" "plus 2600 4300" "plus/done 900 1000" "plus/canceled 900 1000"
  "privacy 5000 10000" "terms 4900 9200" "support 1900 3000" "404 900 1000")
n=0
for p in "${pages[@]}"; do
  read -r page dh ph <<< "$p"
  if [ -n "${PAGES:-}" ] && [[ " $PAGES " != *" $page "* ]]; then continue; fi
  name=${page//\//-}
  for scheme in light dark; do
    flags=(); [ "$scheme" = dark ] && flags=(--force-dark-mode --enable-features=WebUIDarkMode)
    for size in "desktop 1280 $dh" "phone 390 $ph"; do
      read -r kind w h <<< "$size"
      n=$((n + 1))
      chromium --headless=new --no-sandbox --disable-gpu --hide-scrollbars --force-device-scale-factor=1 \
        --force-prefers-reduced-motion "${flags[@]}" --window-size="$w,$h" \
        --screenshot="$out/$(printf %02d $n)_${name}_${kind}_${scheme}.png" \
        "http://localhost:4173/$page.html" > /dev/null 2>&1
    done
  done
done
# Flat UI compresses well: about a third of the size, no visible change.
pngquant --quality=80-95 --skip-if-larger --strip --ext .png --force -- "$out"/*.png
ls "$out"
