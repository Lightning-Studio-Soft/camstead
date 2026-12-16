#!/usr/bin/env bash
# xdotool and a screenshot on the Xvfb display of app_session.sh (README
# here): x.sh <home> <shot name> [xdotool args…]; the shot goes to <home>/../shots-xvfb/.
home=$1; name=$2; shift 2
for p in xdotool imagemagick; do PATH=$(nix build --no-link --print-out-paths "nixpkgs#$p" | grep -v -- -dev | head -1)/bin:$PATH; done
export DISPLAY=$(cat "$home/display")
[ $# -gt 0 ] && xdotool "$@"
sleep "${WAIT:-2}"
mkdir -p "$home/../shots-xvfb"
import -window root "$home/../shots-xvfb/$name.png"
magick "$home/../shots-xvfb/$name.png" -resize 60% "$home/../shots-xvfb/small.png"
