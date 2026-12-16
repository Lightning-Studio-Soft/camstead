#!/usr/bin/env bash
# The computers' app icon (ADR 0109): assets/icon/icon.png, the phones'
# full-bleed square, as a rounded square of 824 px on a transparent 1024
# canvas (Apple's grid for macOS; Windows and Linux use the same picture).
# flutter_launcher_icons turns it into the macOS AppIcon set and the
# Windows .ico; linux/CMakeLists.txt installs it beside the app.
#   nix develop ..#site -c tool/desktop_icon.sh    (from app/; needs ImageMagick)
set -euo pipefail
cd "$(dirname "$0")/.."
src=assets/icon/icon.png
out=assets/icon/desktop.png
magick "$src" -resize 824x824 \
  \( -size 824x824 xc:none -fill white -draw "roundrectangle 0,0 823,823 185,185" \) \
  -alpha set -compose DstIn -composite -compose Over \
  -background none -gravity center -extent 1024x1024 \
  -depth 8 -strip "$out"
cp "$out" linux/runner/resources/app_icon.png
echo "wrote $out and linux/runner/resources/app_icon.png"
