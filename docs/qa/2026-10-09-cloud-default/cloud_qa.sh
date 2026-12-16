#!/usr/bin/env bash
# Phase 2e on an emulator: a fresh hub whose owner picks Camstead cloud in
# the app's first setup, then live video "from away" through the deployed
# cloud. Runs app/integration_test/cloud_default_test.dart.
#
#   cd app && CLOUD_URL=<ApiUrl of camstead-cloud-dev> MEDIAMTX=<mediamtx> \
#     nix develop .. -c ../docs/qa/2026-10-09-cloud-default/cloud_qa.sh emulator-5556 <out dir>
#
# The camera is an ffmpeg test pattern served by mediamtx (no real home).
# "Away" = the hub's API port rejected inside the (rooted) emulator.
set -u
dev=$1 out=$2
root=$(cd "$(dirname "$0")/../../.." && pwd)
host_ip=${HOST_IP:-$(ip -4 -o addr show scope global | awk '{print $4}' | cut -d/ -f1 | head -1)}
cloud=${CLOUD_URL:?the deployed ApiUrl (make outputs ENV=dev)}
mediamtx=${MEDIAMTX:-mediamtx}
logs=$(mktemp -d)
data="$logs/fresh-hub"
port=18448
hub="$root/hub/target/debug/camstead-hub"
say() { printf '%s %s\n' "$(date +%T)" "$*"; }
emu() { adb -s "$dev" shell "$@"; }
rules=(
  "OUTPUT -d $host_ip -p tcp --dport $port -j REJECT --reject-with tcp-reset"
  "OUTPUT -d 10.0.2.2 -p tcp --dport $port -j REJECT --reject-with tcp-reset"
)
pids=()
cleanup() {
  for r in "${rules[@]}"; do emu iptables -D $r 2>/dev/null; done
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
  say "stopped; logs in $logs"
}
trap cleanup EXIT

(cd "$root/hub" && cargo build -q -p camstead-hub) || exit 1
adb -s "$dev" root >/dev/null && sleep 2 && adb -s "$dev" wait-for-device
curl -fsS "$cloud/v1/helper" >/dev/null || { say "the cloud doesn't answer at $cloud"; exit 1; }

# Any path, RTSP over TCP only (no UDP ports to clash with).
printf 'rtspTransports: [tcp]\nhls: no\nwebrtc: no\nsrt: no\nrtmp: no\npaths:\n  all_others:\n' >"$logs/mediamtx.yml"
(cd "$logs" && exec "$mediamtx" mediamtx.yml >"$logs/mediamtx.log" 2>&1) &
pids+=($!)
sleep 1
ffmpeg -hide_banner -loglevel error -re -f lavfi -i testsrc2=size=896x512:rate=10 \
  -c:v libx264 -preset ultrafast -tune zerolatency -g 10 -pix_fmt yuv420p \
  -f rtsp rtsp://127.0.0.1:8554/qa >"$logs/ffmpeg.log" 2>&1 &
pids+=($!)
mkdir -p "$data"
RUST_LOG=info,str0m=warn "$hub" --data-dir "$data" --port $port --udp-port 18558 \
  --hosted-cloud-url "$cloud" run >"$logs/hub.log" 2>&1 &
pids+=($!)
sleep 4
link=$("$hub" --data-dir "$data" --port $port pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
[ -n "$link" ] || { say "no pairing link"; exit 1; }
say "fresh hub (home only until its owner chooses), test camera, cloud $cloud"

cd "$root/app"
"$root/app/tool/capture_shots.sh" "$dev" "$out" integration_test/cloud_default_test.dart \
  --dart-define=PAIR_URI="$link" 2>&1 | while IFS= read -r line; do
  printf '%s\n' "$line"
  case "$line" in
    *"CAMSTEAD_STEP block_lan"*)
      for r in "${rules[@]}"; do emu iptables -I $r; done
      say "the hub's API is unreachable from the phone: only the cloud remains"
      ;;
  esac
done
status=${PIPESTATUS[0]}
"$hub" --data-dir "$data" --hosted-cloud-url "$cloud" info 2>/dev/null | grep 'away access'
grep -h 'rendezvous ready\|remote session accepted' "$logs/hub.log" | head -3
exit "$status"
