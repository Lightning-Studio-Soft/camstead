#!/usr/bin/env bash
# Renders the demo hub's clips (assets/demo/clip_<scene>_<kind>.mp4), one per
# picture of a subject: the empty scene, a cross-fade to the subject, then a
# slow push-in. 12 s, 640x360, H.264, a keyframe every second (like a
# camera's sub stream, so trims snap the same way). Needs ffmpeg (build time
# only; never a runtime dependency). `make demo-assets` runs it.
set -euo pipefail
cd "$(dirname "$0")/../assets/demo"
rm -f clip_*.mp4
for subject in living_person living_pet door_person yard_person yard_pet yard_vehicle; do
  bare="${subject%%_*}"
  out="clip_${subject}.mp4"
  ffmpeg -loglevel error -y -i "$bare.png" -i "$subject.png" -filter_complex "\
[0:v]scale=1280:-2,zoompan=z='1+0.0002*on':x='iw/2-(iw/zoom/2)':y='ih/2-(ih/zoom/2)':d=100:s=640x360:fps=25,format=yuv420p,settb=1/25[a];\
[1:v]scale=1280:-2,zoompan=z='min(1.02+0.0007*on,1.16)':x='iw/2-(iw/zoom/2)':y='ih/2-(ih/zoom/2)':d=225:s=640x360:fps=25,format=yuv420p,settb=1/25[b];\
[a][b]xfade=transition=fade:duration=1:offset=3[v]" \
    -map "[v]" -c:v libx264 -preset veryslow -crf 33 -g 25 -keyint_min 25 -sc_threshold 0 \
    -pix_fmt yuv420p -movflags +faststart "$out"
  echo "$out $(stat -c %s "$out") bytes"
done
