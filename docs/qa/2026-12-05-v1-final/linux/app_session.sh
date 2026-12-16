#!/usr/bin/env bash
# Runs the Linux AppImage as a user would (README here), with its own HOME,
# its own D-Bus session (an unlocked GNOME Keyring for the app's keys, and
# dbus-monitor logging the notifications it sends), on this machine's
# Wayland display (DISPLAY_MODE=wayland, the default) or on Xvfb
# (DISPLAY_MODE=xvfb, 1440x900, for xdotool). The AppImage goes through
# appimage-run (NixOS has no FHS). Nothing of the user's own keyring or
# desktop settings is touched.
#   app_session.sh <home> <AppImage> [args…]
# Writes <home>/session.log (the app's output) and <home>/notify.log.
set -uo pipefail
home=${1:?home}; img=${2:?AppImage}; shift 2
mkdir -p "$home"; home=$(cd "$home" && pwd)
# A short runtime folder: a unix socket path must stay under 108 bytes.
run=$(mktemp -d "${TMPDIR:-/tmp}/camstead-app.XXXXXX"); chmod 700 "$run"; trap 'rm -rf "$run"' EXIT
cat > "$run/bus.conf" <<'B'
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy>
</busconfig>
B
cat > "$run/inner.sh" <<'I'
printf '\n' | gnome-keyring-daemon --foreground --unlock --components=secrets > "$HOME/keyring.log" 2>&1 &
k=$!
dbus-monitor --session "interface='org.freedesktop.Notifications'" > "$HOME/notify.log" 2>&1 &
m=$!
for _ in $(seq 1 50); do dbus-send --session --print-reply --dest=org.freedesktop.DBus / org.freedesktop.DBus.NameHasOwner string:org.freedesktop.secrets 2>/dev/null | grep -q true && break; sleep 0.1; done
echo $$ > "$HOME/session.pid"
appimage-run "$@" > "$HOME/session.log" 2>&1
s=$?
kill $k $m 2>/dev/null
exit $s
I
common=(HOME="$home" XDG_DATA_HOME="$home/.local/share" XDG_CONFIG_HOME="$home/.config" XDG_CACHE_HOME="$home/.cache" GTK_USE_PORTAL=0)
if [ "${DISPLAY_MODE:-wayland}" = xvfb ]; then
  pulse=$run/pulse; mkdir -p "$pulse"
  env "${common[@]}" XDG_RUNTIME_DIR="$run" WAYLAND_DISPLAY= GDK_BACKEND=x11 PULSE_SERVER=tcp:127.0.0.1:${PULSE_TCP:-18499} \
    xvfb-run -a -e "$home/xvfb.log" -s "-screen 0 ${SIZE:-1440x900}x24" \
    bash -c 'echo "$DISPLAY" > "$HOME/display"; env -u DBUS_SESSION_BUS_ADDRESS pulseaudio --daemonize=no --exit-idle-time=-1 -n -L module-native-protocol-unix -L "module-native-protocol-tcp port=${PULSE_TCP:-18499} listen=127.0.0.1 auth-anonymous=1" -L module-null-sink -L module-always-sink > "$XDG_RUNTIME_DIR/pulse.log" 2>&1 & exec dbus-run-session --config-file="$0" -- bash "$1" "${@:2}"' \
    "$run/bus.conf" "$run/inner.sh" "$img" "$@"
else
  # XWayland (DISPLAY_MODE=x11) lets xdotool and import reach the window.
  if [ "${DISPLAY_MODE:-wayland}" = x11 ]; then wl=; gdk=x11; else wl="/run/user/$(id -u)/${WAYLAND_DISPLAY:-wayland-1}"; gdk=wayland; fi
  env "${common[@]}" XDG_RUNTIME_DIR="$run" WAYLAND_DISPLAY="$wl" GDK_BACKEND=$gdk DISPLAY="${DISPLAY:-:0}" \
    PULSE_SERVER="unix:/run/user/$(id -u)/pulse/native" \
    dbus-run-session --config-file="$run/bus.conf" -- bash "$run/inner.sh" "$img" "$@"
fi
