#!/usr/bin/env bash
# The Linux AppImage here, as a NixOS user runs it (the AppImage binfmt
# handler, appimage-run, gives it an FHS system), on its own X server
# (Xvfb :97, 1440x900) with its own D-Bus session, an unlocked GNOME
# Keyring, a PulseAudio null sink and its own HOME, so nothing of this
# machine's desktop is touched (README.md in the folder above). Then drive
# it from other commands with DISPLAY=:97 (xdotool, import).
#   docs/qa/2026-10-27-desktop-release/linux/xvfb_session.sh start <the .AppImage> <run dir>
#   docs/qa/2026-10-27-desktop-release/linux/xvfb_session.sh stop <run dir>
# Inside `nix develop .#desktop` (Xvfb, dbus, gnome-keyring, pulseaudio).
# Everything started is stopped by its pid (run dir/*.pid), never by name.
set -euo pipefail
cmd=${1:?start or stop}
if [ "$cmd" = stop ]; then
  run=$(cd "${2:?the run dir}" && pwd)
  for p in app keyring pulse session xvfb; do
    [ -f "$run/$p.pid" ] && kill "$(cat "$run/$p.pid")" 2> /dev/null || true
  done
  sleep 2
  for p in app keyring pulse session xvfb; do
    [ -f "$run/$p.pid" ] && kill -9 "$(cat "$run/$p.pid")" 2> /dev/null || true
    rm -f "$run/$p.pid"
  done
  [ -f "$run/runtime" ] && rm -rf "$(cat "$run/runtime")" "$run/runtime"
  echo "stopped"
  exit 0
fi
image=$(cd "$(dirname "${2:?the AppImage}")" && pwd)/$(basename "$2")
mkdir -p "${3:?a run dir}"
run=$(cd "$3" && pwd)
home=$run/home
mkdir -p "$home"
# A fresh, short runtime folder each start: the keyring's control socket
# path must fit a socket address (108 bytes; in the run dir it didn't, and
# the keyring stopped with "Address already in use").
rt=$(mktemp -d)
chmod 700 "$rt"
echo "$rt" > "$run/runtime"
Xvfb :97 -screen 0 1440x900x24 -nolisten tcp > "$run/xvfb.log" 2>&1 &
echo $! > "$run/xvfb.pid"
sleep 1
cat > "$run/bus.conf" << 'EOF'
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=/tmp</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
EOF
cat > "$run/inner.sh" << 'EOF'
set -uo pipefail
printf '\n' | gnome-keyring-daemon --foreground --unlock --components=secrets > "$RUN/keyring.log" 2>&1 &
keyring=$!
echo $keyring > "$RUN/keyring.pid"
for _ in $(seq 1 50); do
  dbus-send --session --print-reply --dest=org.freedesktop.DBus / \
    org.freedesktop.DBus.NameHasOwner string:org.freedesktop.secrets 2> /dev/null | grep -q true && break
  sleep 0.1
done
pulseaudio --daemonize=no --exit-idle-time=-1 -n --log-target=stderr \
  -L module-native-protocol-unix -L module-null-sink -L module-always-sink > "$RUN/pulse.log" 2>&1 &
pulse=$!
echo $pulse > "$RUN/pulse.pid"
"$IMAGE" > "$RUN/app.log" 2>&1 &
echo $! > "$RUN/app.pid"
trap 'kill $(cat "$RUN/app.pid") $keyring $pulse 2> /dev/null' TERM EXIT
wait "$(cat "$RUN/app.pid")"
EOF
env -i PATH="$PATH" HOME="$home" USER="${USER:-qa}" DISPLAY=:97 XDG_RUNTIME_DIR="$rt" \
  XDG_DATA_HOME="$home/.local/share" XDG_CONFIG_HOME="$home/.config" XDG_CACHE_HOME="$home/.cache" \
  GDK_BACKEND=x11 GTK_USE_PORTAL=0 LIBGL_ALWAYS_SOFTWARE=1 RUN="$run" IMAGE="$image" \
  dbus-run-session --config-file="$run/bus.conf" -- bash "$run/inner.sh" > "$run/session.log" 2>&1 &
echo $! > "$run/session.pid"
echo "started: DISPLAY=:97, home $home, log $run/app.log"
