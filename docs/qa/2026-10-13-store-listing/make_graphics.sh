#!/usr/bin/env bash
# The Play icon and feature graphic, from committed sources only, and the
# phone screenshots made Play-ready:
#   01_icon_512.png      app/assets/icon/icon.png (the launcher icon) at 512 px, 8-bit RGBA;
#   02_feature_graphic.png  feature_graphic.svg (text in the app's fonts) with
#                        that icon in it, 1024 x 500, no alpha;
#   03_phone_*.png       rendered by app/test/store/store_shots_test.dart
#                        (run it first), flattened to 24-bit.
# Run in the flake's site shell (librsvg, imagemagick), from anywhere:
#   nix develop .#site -c docs/qa/2026-10-13-store-listing/make_graphics.sh
set -euo pipefail
cd "$(dirname "$0")"
REPO=../../..
ICON=$REPO/app/assets/icon/icon.png
FONTS=$REPO/app/assets/fonts
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# 1. The icon: Play wants 512 x 512, 32-bit PNG; it rounds the corners itself.
magick "$ICON" -resize 512x512 -depth 8 -strip PNG32:01_icon_512.png

# 2. The feature graphic: background and text from the SVG, in the app's
#    fonts (not whatever the machine has), like site/scripts/media.sh.
cat > "$work/fonts.conf" <<XML
<?xml version="1.0"?><!DOCTYPE fontconfig SYSTEM "fonts.dtd">
<fontconfig><dir>$(realpath "$FONTS")</dir><cachedir>$work/cache</cachedir></fontconfig>
XML
FONTCONFIG_FILE=$work/fonts.conf rsvg-convert -w 1024 -h 500 feature_graphic.svg -o "$work/bg.png"

# The icon as a 200 px rounded tile (Play's own corner, about 23 %), with a
# soft shadow, centred on the rings at (216, 250).
magick "$ICON" -resize 200x200 -depth 8 "$work/icon.png"
magick -size 200x200 xc:black -fill white -draw 'roundrectangle 0,0,199,199,46,46' "$work/mask.png"
magick "$work/icon.png" "$work/mask.png" -alpha off -compose CopyOpacity -composite "$work/tile.png"
magick "$work/bg.png" \
  \( "$work/tile.png" -background '#021F1D' -shadow 45x14+0+0 \) -geometry +88+132 -composite \
  "$work/tile.png" -geometry +116+150 -composite \
  -alpha off -strip PNG24:02_feature_graphic.png

# 3. Play takes screenshots as 24-bit PNG (no alpha). The renders of
#    app/test/store/store_shots_test.dart are opaque RGBA: drop the channel
#    (same pixels, so that test still passes against these files).
for shot in 03_phone_*.png; do
  [[ $(magick identify -format '%[opaque]' "$shot") == True ]] || {
    echo "$shot has transparent pixels" >&2
    exit 1
  }
  magick "$shot" -alpha off -strip PNG24:"$shot"
done

ls -l ./*.png | awk '{print $5, $NF}'
