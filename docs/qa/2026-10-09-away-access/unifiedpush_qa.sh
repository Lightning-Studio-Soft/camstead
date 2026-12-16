#!/usr/bin/env bash
# Alerts with no Google and no Camstead server: an isolated QA hub (no
# camera, no helper) sends Web Push straight to the ntfy app on an emulator,
# through a ntfy server on this machine. Checks delivery with the app open
# (app/integration_test/unified_push_test.dart) and again with its process
# killed (the plugin restarts it in the background to show the alert).
#
#   cd app && nix develop .. -c ../docs/qa/2026-10-09-away-access/unifiedpush_qa.sh emulator-5556
#
# Needs the ntfy app installed on the emulator with its default server set
# to http://$HOST_IP:2586 (README.md) and `ntfy` (nixpkgs ntfy-sh) in NTFY.
set -u
dev=$1
root=$(cd "$(dirname "$0")/../../.." && pwd)
host_ip=${HOST_IP:-$(ip -4 -o addr show scope global | awk '{print $4}' | cut -d/ -f1 | head -1)}
logs=$(mktemp -d)
data="$logs/qa-hub"
hub="$root/hub/target/debug/camstead-hub"
probe="$root/hub/target/debug/examples/push_probe"
ntfy=${NTFY:-ntfy}
say() { printf '%s %s\n' "$(date +%T)" "$*"; }
pids=()
cleanup() {
  [ -x "$hub" ] && "$hub" --data-dir "$data" unpair --all >/dev/null 2>&1
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
  say "stopped; logs in $logs"
}
trap cleanup EXIT

adb -s "$dev" shell pm list packages | grep -q 'package:io.heckel.ntfy$' ||
  { say "install the ntfy app on $dev first (README.md)"; exit 1; }
(cd "$root/hub" && cargo build -q -p camstead-hub --bin camstead-hub --example push_probe) || exit 1
# The real app (the test build later overwrites the same output path).
(cd "$root/app" && fvm flutter build apk --debug >/dev/null) || exit 1
cp "$root/app/build/app/outputs/flutter-apk/app-debug.apk" "$logs/camstead.apk"
if ! curl -fsS "http://$host_ip:2586/v1/health" >/dev/null 2>&1; then
  "$ntfy" serve --listen-http "$host_ip:2586" --base-url "http://$host_ip:2586" \
    --cache-file "$logs/ntfy.db" >"$logs/ntfy.log" 2>&1 &
  pids+=($!)
  sleep 2
fi
mkdir -p "$data"
"$hub" --data-dir "$data" --port 18446 --udp-port 18556 run >"$logs/hub.log" 2>&1 &
pids+=($!)
sleep 3
link=$("$hub" --data-dir "$data" --port 18446 pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
[ -n "$link" ] || { say "no pairing link"; exit 1; }
say "QA hub (no helper) and ntfy server up on $host_ip"

# ntfy must have been opened once (a fresh or force-stopped app can't receive
# broadcasts, as on a real phone) and may show notifications.
adb -s "$dev" shell pm grant io.heckel.ntfy android.permission.POST_NOTIFICATIONS
adb -s "$dev" shell am force-stop io.heckel.ntfy
adb -s "$dev" shell am start -W -n io.heckel.ntfy/.ui.MainActivity >/dev/null
sleep 2
adb -s "$dev" shell input keyevent KEYCODE_HOME
# Camstead may show notifications as soon as the test installs it.
(
  for _ in $(seq 1 300); do
    if adb -s "$dev" shell pm list packages 2>/dev/null | grep -q "package:com.mycamstead.app$"; then
      adb -s "$dev" shell pm grant com.mycamstead.app android.permission.POST_NOTIFICATIONS 2>/dev/null && break
    fi
    sleep 1
  done
) </dev/null &
pids+=($!)

notes() { adb -s "$dev" shell dumpsys notification --noredact | grep -c 'pkg=com.mycamstead.app'; }
cd "$root/app"
fvm flutter test integration_test/unified_push_test.dart -d "$dev" --no-uninstall \
  --dart-define=PAIR_URI="$link" 2>&1 | while IFS= read -r line; do
  printf '%s\n' "$line"
  case "$line" in
    *"CAMSTEAD_RESULT UP_READY"*) "$probe" "$data" >>"$logs/probe.log" 2>&1 & ;;
  esac
done
status=${PIPESTATUS[0]}
[ "$status" = 0 ] || exit "$status"

# The app closed. The test build runs the test as its entry point, so put
# the real app build over it (its data, pairing and UnifiedPush keys stay).
adb -s "$dev" install -r "$logs/camstead.apk" >/dev/null || exit 1
# Home screen, process killed (not force-stopped, which
# would block the distributor's broadcast as it would on a real phone).
adb -s "$dev" shell input keyevent KEYCODE_HOME
sleep 2
adb -s "$dev" shell am kill com.mycamstead.app
sleep 2
[ -z "$(adb -s "$dev" shell pidof com.mycamstead.app)" ] || { say "the app is still running"; exit 1; }
before=$(notes)
say "app process gone; $before Camstead notification(s) showing; sending another alert"
start=$SECONDS
"$probe" "$data" >>"$logs/probe.log" 2>&1
until [ "$(notes)" -gt "$before" ]; do
  if ((SECONDS - start > 45)); then say "FAIL: no alert with the app closed"; exit 1; fi
  sleep 1
done
say "OK: alert shown with the app closed after $((SECONDS - start)) s" \
  "(process restarted: $(adb -s "$dev" shell pidof com.mycamstead.app >/dev/null && echo yes || echo no))"
adb -s "$dev" shell dumpsys notification --noredact | grep -A12 'pkg=com.mycamstead.app' |
  grep -E 'android.title=|android.text=|channel=' | head -4
