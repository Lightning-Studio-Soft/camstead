#!/usr/bin/env bash
# Frames of the computer-made camera scenes, named as the demo hub names its
# pictures (app/assets/demo), for app/test/store/play_shots_test.dart.
#   scenes.sh <scene videos folder> <out folder>
# The folder holds front_door.mp4, driveway.mp4, backyard.mp4, living_room.mp4.
set -euo pipefail
src=${1:?scene videos folder}
out=${2:?out folder}
ffmpeg=${FFMPEG:-ffmpeg}
mkdir -p "$out"
frame() { # video, second, picture
  "$ffmpeg" -v error -y -ss "$2" -i "$src/$1.mp4" -frames:v 1 "$out/$3.png"
}
# Front Door: the delivery at the door (the doorbell's picture and its event).
frame front_door 13.5 door
cp "$out/door.png" "$out/door_person.png"
# Driveway: a car parked (its picture), a car arriving (its event).
frame driveway 10.4 yard
frame driveway 5.6 yard_vehicle
# Backyard at night: the dog out (its picture; its pet events show it too).
frame backyard 7.5 garage
# Living Room: empty (its picture), the cat on the rug (its event).
frame living_room 0.8 living
frame living_room 4.0 living_pet
ls "$out"
