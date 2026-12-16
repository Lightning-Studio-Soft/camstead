#!/usr/bin/env bash
# Phase 2c on an emulator (ADR 0009): this script is the owner, over the hub
# API; the app on the emulator is a viewer invited to the "Outside" group.
# Runs app/integration_test/sharing_test.dart.
#
#   cd app && MEDIAMTX=<mediamtx> nix develop .. -c \
#     ../docs/qa/2026-10-09-sharing/sharing_qa.sh emulator-5556 <out dir>
#
# The cameras are ffmpeg test patterns served by mediamtx (no real home).
#
# AWAY=1: the hub uses a self-hosted helper (camstead-helper) and its API
# port is blocked inside the (rooted) emulator before the app starts, so the
# invite pairs through the rendezvous; runs sharing_away_test.dart instead.
set -u
dev=$1 out=$2
root=$(cd "$(dirname "$0")/../../.." && pwd)
mediamtx=${MEDIAMTX:-mediamtx}
logs=$(mktemp -d)
host_ip=${HOST_IP:-$(ip -4 -o addr show scope global | awk '{print $4}' | cut -d/ -f1 | head -1)}
away=${AWAY:-}
helper="$root/cloud/target/debug/camstead-helper"
emu() { adb -s "$dev" shell "$@"; }
rules=(
  "OUTPUT -d $host_ip -p tcp --dport 18449 -j REJECT --reject-with tcp-reset"
  "OUTPUT -d 10.0.2.2 -p tcp --dport 18449 -j REJECT --reject-with tcp-reset"
)
data="$logs/fresh-hub"
port=18449
hub="$root/hub/target/debug/camstead-hub"
api="https://127.0.0.1:$port"
say() { printf '%s %s\n' "$(date +%T)" "$*"; }
pids=()
cleanup() {
  if [ -n "$away" ]; then for r in "${rules[@]}"; do emu iptables -D $r 2>/dev/null; done; fi
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
  say "stopped; logs in $logs"
}
trap cleanup EXIT

# The owner's calls (self-signed hub: no pin needed on this machine).
call() { # method path [json]
  curl -ksS -X "$1" "$api$2" -H "Authorization: Bearer ${owner:-}" \
    -H 'content-type: application/json' ${3:+-d "$3"}
}

(cd "$root/hub" && cargo build -q -p camstead-hub) || exit 1
if [ -n "$away" ]; then
  (cd "$root/cloud" && cargo build -q -p camstead-selfhost) || exit 1
  adb -s "$dev" root >/dev/null && sleep 2 && adb -s "$dev" wait-for-device
  PORT=8791 DATA_DIR="$logs/helper" "$helper" >"$logs/helper.log" 2>&1 &
  pids+=($!)
  cloud=(--cloud-url "http://$host_ip:8791")
else
  cloud=(--no-cloud)
fi

printf 'rtspTransports: [tcp]\nhls: no\nwebrtc: no\nsrt: no\nrtmp: no\npaths:\n  all_others:\n' >"$logs/mediamtx.yml"
(cd "$logs" && exec "$mediamtx" mediamtx.yml >"$logs/mediamtx.log" 2>&1) &
pids+=($!)
sleep 1
for cam in front:testsrc2 garage:smptebars; do
  ffmpeg -hide_banner -loglevel error -re -f lavfi -i "${cam#*:}=size=896x512:rate=10" \
    -c:v libx264 -preset ultrafast -tune zerolatency -g 10 -pix_fmt yuv420p \
    -f rtsp "rtsp://127.0.0.1:8554/${cam%%:*}" >"$logs/ffmpeg-${cam%%:*}.log" 2>&1 &
  pids+=($!)
done
mkdir -p "$data"
RUST_LOG=info,str0m=warn "$hub" --data-dir "$data" --port $port --udp-port 18559 \
  "${cloud[@]}" run >"$logs/hub.log" 2>&1 &
pids+=($!)
sleep 4

# The owner pairs with the console code, adds both cameras, groups Front as
# "Outside" and invites a viewer of that group.
console=$("$hub" --data-dir "$data" --port $port pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
code=$(printf '%s' "$console" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(call POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | jq -r .token)
[ -n "$owner" ] && [ "$owner" != null ] || { say "the owner couldn't pair"; exit 1; }
add() { call POST /v1/cameras "{\"brand\":\"rtsp\",\"host\":\"\",\"username\":\"qa\",\"password\":\"test-pattern\",\"name\":\"$1\",\"mainUrl\":\"rtsp://127.0.0.1:8554/$2\"}" | jq -r .id; }
front=$(add Front front)
garage=$(add Garage garage)
group=$(call POST /v1/groups "{\"name\":\"Outside\",\"cameraIds\":[\"$front\"]}" | jq -r .id)
link=$(call POST /v1/invites "{\"role\":\"viewer\",\"scope\":{\"all\":false,\"groups\":[\"$group\"]},\"expiresInMinutes\":60}" | jq -r .uri)
case "$link" in camstead://*) ;; *) say "no invite: $link"; exit 1 ;; esac
say "hub with Front (in Outside) and Garage; invite for a viewer of Outside"
test=integration_test/sharing_test.dart
if [ -n "$away" ]; then
  case "$link" in *"&r="*) ;; *) say "the invite names no helper: $link"; exit 1 ;; esac
  for r in "${rules[@]}"; do emu iptables -I $r; done
  say "the hub's API is unreachable from the phone: only the helper remains"
  test=integration_test/sharing_away_test.dart
fi

cd "$root/app"
"$root/app/tool/capture_shots.sh" "$dev" "$out" "$test" \
  --dart-define=PAIR_URI="$link" 2>&1 | while IFS= read -r line; do
  printf '%s\n' "$line"
  case "$line" in
    *"CAMSTEAD_STEP ungroup"*)
      call PUT "/v1/groups/$group" '{"name":"Outside","cameraIds":[]}' >/dev/null
      say "owner: Front taken out of Outside"
      ;;
    *"CAMSTEAD_STEP remove"*)
      viewer=$(call GET /v1/devices | jq -r '.devices[] | select(.role == "viewer") | .id')
      call DELETE "/v1/devices/$viewer" >/dev/null
      say "owner: the viewer's phone removed"
      ;;
  esac
done
status=${PIPESTATUS[0]}
call GET "/v1/audit?limit=12" | jq -r '.entries[] | "\(.actor): \(.action) \(.subject // "") \(.detail // "")"'
exit "$status"
