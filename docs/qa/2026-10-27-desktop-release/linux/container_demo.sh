#!/usr/bin/env bash
# The Linux AppImage on a plain distribution with a screen (README.md in
# the folder above): a Debian 12 container (or IMAGE=…) with Xvfb, a D-Bus
# session, an unlocked GNOME Keyring and a PulseAudio null sink. It opens
# the app, taps Try demo, opens History and plays a clip (xdotool, at the
# places they are in a 1440x900 screen), and saves a screenshot of each
# step and the app's log into <out dir>.
#   docs/qa/2026-10-27-desktop-release/linux/container_demo.sh <the .AppImage> <out dir>
# The AppImage is unpacked with unsquashfs first (containers.sh says why).
set -euo pipefail
image=$(cd "$(dirname "${1:?the AppImage}")" && pwd)/$(basename "$1")
out=${2:?an output folder}
mkdir -p "$out"
out=$(cd "$out" && pwd)
base=${IMAGE:-docker.io/library/debian:12}
dir=$(mktemp -d)
trap 'docker run --rm -v "$dir:/x" docker.io/library/debian:12 rm -rf /x/AppDir > /dev/null 2>&1; rm -rf "$dir"' EXIT
docker run --rm -v "$image:/in/camstead.AppImage:ro" -v "$dir:/x" camstead-app-release-builder:3.47.5 bash -c '
  off=$(readelf -h /in/camstead.AppImage | awk "/Start of section headers/{s=\$5} /Size of section headers/{z=\$5} /Number of section headers/{n=\$5} END{print s+z*n}")
  unsquashfs -q -n -o "$off" -d /x/AppDir /in/camstead.AppImage && chmod -R a+rX /x/AppDir'
docker run --rm -v "$dir/AppDir:/app:ro" -v "$out:/out" "$base" bash -c '
set -u
apt-get update -qq > /dev/null
apt-get install -y -qq --no-install-recommends libgtk-3-0 libgl1 libegl1 libegl-mesa0 libgles2 libgbm1 libgl1-mesa-dri libpulse0 libasound2 \
  xdg-user-dirs xvfb dbus dbus-x11 gnome-keyring pulseaudio xdotool imagemagick > /dev/null 2>&1
. /etc/os-release
echo "== $PRETTY_NAME with Xvfb, D-Bus, GNOME Keyring and PulseAudio"
export HOME=/tmp/home XDG_RUNTIME_DIR=/tmp/rt DISPLAY=:99 GDK_BACKEND=x11 GTK_USE_PORTAL=0 NO_AT_BRIDGE=1
mkdir -p "$HOME" "$XDG_RUNTIME_DIR" && chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1440x900x24 -nolisten tcp > /out/xvfb.log 2>&1 &
sleep 1
cat > /tmp/inner.sh <<EOF
printf "\n" | gnome-keyring-daemon --foreground --unlock --components=secrets > /out/keyring.log 2>&1 &
sleep 2
pulseaudio --daemonize=no --exit-idle-time=-1 -n -L module-native-protocol-unix -L module-null-sink -L module-always-sink > /out/pulse.log 2>&1 &
sleep 1
APPIMAGE=/opt/Camstead.AppImage /app/AppRun > /out/app.log 2>&1 &
app=\$!
shot() { import -window root "/out/\$1.png"; echo "   \$1.png"; }
sleep 20; shot 01_welcome
xdotool mousemove 769 722 click 1; sleep 8; shot 02_demo
xdotool mousemove 180 124 click 1; sleep 5; shot 03_history
xdotool mousemove 500 430 click 1; sleep 3; shot 04_clip_start
sleep 6; shot 05_clip_later
kill \$app
EOF
dbus-run-session -- bash /tmp/inner.sh
grep -i "mpv\|media_kit\|VideoOutput\|error" /out/app.log | head -10 | sed "s/^/   log: /"
'
