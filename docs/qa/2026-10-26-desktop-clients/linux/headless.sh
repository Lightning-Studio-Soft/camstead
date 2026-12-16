#!/usr/bin/env bash
# Runs a command for the Linux desktop app headless (ADR 0109; README in
# the folder above): its own X server (Xvfb, 1440x900), its own D-Bus
# session and an unlocked GNOME Keyring there (the Secret Service the app
# keeps its keys in), and its own HOME, so nothing of this machine's
# desktop or keyring is touched. Inside `nix develop .#desktop` (from the
# repository root):
#   docs/qa/2026-10-26-desktop-clients/linux/headless.sh <home dir> <command…>
# NO_KEYRING=1 leaves the keyring out (the app's "Keyring needed" page).
# NO_SOUND=1 leaves the sound server out: a Linux with no PulseAudio or
# PipeWire (docs/qa/2026-12-05-v1-final/linux-audio).
# SHOT_SIZE sets the screen (default 1440x900). DISPLAY_FROM: the first X
# display to try (runs started together must not race for one).
set -euo pipefail
home=${1:?a home folder for the run}
shift
mkdir -p "$home"
home=$(cd "$home" && pwd)
run=$(mktemp -d)
chmod 700 "$run"
trap 'rm -rf "$run"' EXIT
# A session bus that starts no service: the desktop's portals (whose
# Settings the Flutter engine reads at start) would answer slowly or not at
# all here, and stall the first frame.
cat > "$run/bus.conf" <<'EOF'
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
cat > "$run/inner.sh" <<'EOF'
set -euo pipefail
keyring=
if [ -z "${NO_KEYRING:-}" ]; then
  # A new login keyring with an empty password, unlocked, for this session.
  printf '\n' | gnome-keyring-daemon --foreground --unlock --components=secrets > /dev/null 2>&1 &
  keyring=$!
  for _ in $(seq 1 50); do
    dbus-send --session --print-reply --dest=org.freedesktop.DBus / \
      org.freedesktop.DBus.NameHasOwner string:org.freedesktop.secrets 2>/dev/null \
      | grep -q true && break
    sleep 0.1
  done
fi
# A sound server with a null sink, unless NO_SOUND is set.
pulse=
if [ -z "${NO_SOUND:-}" ]; then
  pulseaudio --daemonize=no --exit-idle-time=-1 -n --log-target=stderr \
    -L module-native-protocol-unix -L module-null-sink -L module-always-sink \
    > "$XDG_RUNTIME_DIR/pulse.log" 2>&1 &
  pulse=$!
  for _ in $(seq 1 50); do [ -S "$XDG_RUNTIME_DIR/pulse/native" ] && break; sleep 0.1; done
fi
# The app's GTK, libmpv and GL (flake.nix, APP_LD_LIBRARY_PATH).
export LD_LIBRARY_PATH="$APP_LD_LIBRARY_PATH:/run/opengl-driver/lib"
export LIBGL_ALWAYS_SOFTWARE=1
# No PipeWire server here: libpipewire gets no plugins, or libmpv's
# PipeWire output can freeze the app (app/agent-notes/builds-and-release.md
# "Traps: desktop builds"). The app does the same with no server, but
# journeys run it as a phone.
export SPA_PLUGIN_DIR=/dev/null
status=0
"$@" || status=$?
[ -n "$keyring" ] && kill "$keyring" 2>/dev/null
[ -n "$pulse" ] && kill "$pulse" 2>/dev/null
exit $status
EOF
PUB_CACHE=${PUB_CACHE:-$HOME/.pub-cache} HOME=$home \
  XDG_DATA_HOME=$home/.local/share XDG_CONFIG_HOME=$home/.config \
  XDG_CACHE_HOME=$home/.cache XDG_RUNTIME_DIR=$run \
  WAYLAND_DISPLAY= GDK_BACKEND=x11 GTK_USE_PORTAL=0 \
  xvfb-run -a -n "${DISPLAY_FROM:-99}" -s "-screen 0 ${SHOT_SIZE:-1440x900}x24" \
  dbus-run-session --config-file="$run/bus.conf" -- bash "$run/inner.sh" "$@"
