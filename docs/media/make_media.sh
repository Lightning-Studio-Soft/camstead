#!/usr/bin/env bash
# Makes the README's phone pictures and its short video, in demo mode only
# (AGENTS.md rule 11), on an Android emulator:
#   docs/media/make_media.sh <device> [out dir]   (from the repository root,
#   inside `nix develop`; the emulator: agent-notes/toolchain.md)
# Runs app/integration_test/readme_media_test.dart, takes a screenshot at each
# "CAMSTEAD_SHOT <name>" and records the screen between "CAMSTEAD_REC start"
# and "CAMSTEAD_REC stop", and taps the screen at each "CAMSTEAD_TAP x y"
# (Android's touch dots on). Writes <out>/phone-*.png, <out>/demo.mp4 and
# <out>/demo.gif (out: docs/media). The raw frames stay in app/build/media.
set -uo pipefail
device="$1"
root="$(cd "$(dirname "$0")/../.." && pwd)"
out="$(cd "${2:-$root/docs/media}" && pwd)"
raw="$root/app/build/media"
mkdir -p "$raw" "$root/app/build/tmp"
export TMPDIR="$root/app/build/tmp"
cd "$root/app"

adb -s "$device" shell pm grant com.mycamstead.app android.permission.POST_NOTIFICATIONS >/dev/null 2>&1 || true
# A clean status bar: demo mode's clock, full battery and signal, no icons.
adb -s "$device" shell settings put global sysui_demo_allowed 1
sysui() { adb -s "$device" shell am broadcast -a com.android.systemui.demo -e command "$@" >/dev/null; }
sysui enter
sysui clock -e hhmm 0941
sysui battery -e level 100 -e plugged false
sysui network -e wifi show -e level 4 -e mobile hide
sysui notifications -e visible false
touches=$(adb -s "$device" shell settings get system show_touches | tr -d '\r')
adb -s "$device" shell settings put system show_touches 1

fvm flutter test integration_test/readme_media_test.dart -d "$device" 2>&1 | while IFS= read -r line; do
  printf '%s\n' "$line"
  case "$line" in
    *CAMSTEAD_SHOT*)
      name="${line##*CAMSTEAD_SHOT }"
      name="${name//[^A-Za-z0-9_.-]/}"
      adb -s "$device" exec-out screencap -p > "$raw/$name.png" < /dev/null
      ;;
    *CAMSTEAD_TAP*)
      xy="${line##*CAMSTEAD_TAP }"
      xy="${xy//[^0-9 ]/}"
      # shellcheck disable=SC2086 # two numbers
      adb -s "$device" shell input tap $xy < /dev/null
      ;;
    *"CAMSTEAD_REC start"*)
      adb -s "$device" shell screenrecord --bit-rate 12000000 /sdcard/readme.mp4 < /dev/null &
      ;;
    *"CAMSTEAD_REC stop"*)
      adb -s "$device" shell pkill -INT screenrecord < /dev/null
      sleep 2
      adb -s "$device" pull /sdcard/readme.mp4 "$raw/demo.mp4" < /dev/null >/dev/null
      ;;
  esac
done
status=${PIPESTATUS[0]}
sysui exit
adb -s "$device" shell settings put system show_touches "${touches:-0}"
[ "$status" = 0 ] || { echo "the journey failed ($status)"; exit "$status"; }

# Phone pictures: 540 px wide, enough for a README grid.
for f in "$raw"/0*.png; do
  n="$(basename "$f" .png)"; n="${n#0?_}"; n="${n//_/-}"
  ffmpeg -loglevel error -y -i "$f" -vf scale=540:-2:flags=lanczos "$out/phone-$n.png"
done

# The video: 480 px wide H.264 for the MP4, then a 400 px GIF from its own
# palette at 12 frames a second (GitHub plays GIFs in a loop, up to 10 MB).
ffmpeg -loglevel error -y -i "$raw/demo.mp4" -an \
  -vf "scale=480:-2:flags=lanczos,fps=30" -c:v libx264 -preset slow -crf 24 \
  -pix_fmt yuv420p -movflags +faststart "$out/demo.mp4"
ffmpeg -loglevel error -y -i "$raw/demo.mp4" -vf \
  "fps=12,scale=400:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=256:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle" \
  -loop 0 "$out/demo.gif"
ls -l "$out"
