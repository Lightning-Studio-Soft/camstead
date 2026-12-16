#!/usr/bin/env bash
# Builds the site's pictures and fonts from committed sources (nothing here
# is committed: the privacy check keeps raster images out of site/).
#   - phone screens from docs/qa demo captures (illustrated scenes only,
#     AGENTS.md rule 11), status and gesture bars cropped, as WebP;
#   - the touch icon and the 1200x630 Open Graph card from SVG;
#   - Latin subsets of the app's fonts as WOFF2.
# Run in the flake's `site` shell: `make media`.
set -euo pipefail
cd "$(dirname "$0")/.."
REPO=..
QA=$REPO/docs/qa
FONTS=$REPO/app/assets/fonts
mkdir -p media public/img public/fonts

# name  source  crop-top crop-bottom (pixels of the source)
screens=(
  "live           $QA/2026-10-05-reolink-parity/demo/lagoon_01_live_controls.png        120 72"
  "live-night     $QA/2026-10-05-reolink-parity/demo/lagoon_night_01_live_controls.png  120 72"
  "cameras        $QA/2026-10-04-app-foundation/02_cameras_grid.png                    60  36"
  "cameras-night  $QA/2026-10-04-app-foundation/16_cameras_grid_night.png              60  36"
  "home-away      $QA/2026-10-08-home-away/lagoon_02_home_away.png                     120 72"
  "home-away-night $QA/2026-10-08-home-away/lagoon_night_02_home_away.png              120 72"
)
for s in "${screens[@]}"; do
  read -r name src top bottom <<< "$s"
  magick "$src" -gravity North -chop "0x$top" -gravity South -chop "0x$bottom" \
    -resize '720x>' -strip -quality 82 "media/$name.webp"
done

magick ../app/assets/icon/icon.png -resize 180x180 -strip public/img/apple-touch-icon.png

# The OG card's text uses the app's fonts, not whatever the machine has.
conf=$(mktemp)
trap 'rm -f "$conf"' EXIT
cat > "$conf" <<XML
<?xml version="1.0"?><!DOCTYPE fontconfig SYSTEM "fonts.dtd">
<fontconfig><dir>$(realpath "$FONTS")</dir><cachedir>$(mktemp -d)</cachedir></fontconfig>
XML
FONTCONFIG_FILE=$conf rsvg-convert -w 1200 -h 630 src/og.svg -o public/img/og.png

latin='U+0000-00FF,U+0131,U+0152-0153,U+02BB-02BC,U+02C6,U+02DA,U+02DC,U+2000-206F,U+2074,U+20AC,U+2122,U+2190-2193,U+2212,U+2215,U+FEFF,U+FFFD'
pyftsubset "$FONTS/PlusJakartaSans-VariableFont_wght.ttf" --unicodes="$latin" --layout-features='*' \
  --flavor=woff2 --output-file=public/fonts/jakarta.woff2
pyftsubset "$FONTS/Inter-VariableFont_opsz,wght.ttf" --unicodes="$latin" --layout-features='*' \
  --flavor=woff2 --output-file=public/fonts/inter.woff2

ls -l media public/img public/fonts | awk 'NF > 5 {print $5, $NF}'
