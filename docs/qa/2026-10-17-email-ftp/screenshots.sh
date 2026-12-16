#!/usr/bin/env bash
# Copies the golden renders this README shows (app/test/goldens), numbered.
#   docs/qa/2026-10-17-email-ftp/screenshots.sh   (after `cd app && make goldens`)
set -euo pipefail
ROOT=$(git rev-parse --show-toplevel)
G=$ROOT/app/test/goldens/goldens/linux
Q=$ROOT/docs/qa/2026-10-17-email-ftp
n=1
for name in camera_settings email email_read_only email_week email_hub_camera email_phone_only \
  ftp ftp_cloud_recording hub_email hub_email_phone_only; do
  cp "$G/$name.png" "$Q/$(printf '%02d' $n)_$name.png"
  n=$((n + 1))
done
ls "$Q"/*.png
