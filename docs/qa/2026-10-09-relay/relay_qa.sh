#!/usr/bin/env bash
# Phase 2f on an emulator (ADR 0015): live video through the relay when the
# phone's network blocks P2P, the limit past the free allowance, and home use
# unaffected. Runs app/integration_test/relay_test.dart.
#
#   cd app && MEDIAMTX=<mediamtx> TURNSERVER=<turnserver> nix develop .. -c \
#     ../docs/qa/2026-10-09-relay/relay_qa.sh emulator-5556 <out dir>
#
# The cloud is the local server (DynamoDB Local) with coturn as its TURN
# provider and a usage file standing in for Cloudflare's analytics. The
# camera is an ffmpeg test pattern (no real home). "A network that blocks
# P2P" = the hub's API port and media port rejected inside the (rooted)
# emulator; only the rendezvous and coturn remain.
set -u
dev=$1 out=$2
root=$(cd "$(dirname "$0")/../../.." && pwd)
host_ip=${HOST_IP:-$(ip -4 -o addr show scope global | awk '{print $4}' | cut -d/ -f1 | head -1)}
mediamtx=${MEDIAMTX:-mediamtx}
turnserver=${TURNSERVER:-turnserver}
logs=$(mktemp -d)
data="$logs/fresh-hub"
api_port=18450 udp_port=18560 cloud_port=8792
hub="$root/hub/target/debug/camstead-hub"
cloud="$root/cloud/target/debug/camstead-cloud"
secret=$(head -c 24 /dev/urandom | base64 | tr -d '/+=')
usage="$logs/usage.json"
echo '{}' >"$usage"
say() { printf '%s %s\n' "$(date +%T)" "$*"; }
emu() { adb -s "$dev" shell "$@"; }
rules=(
  "OUTPUT -d $host_ip -p tcp --dport $api_port -j REJECT --reject-with tcp-reset"
  "OUTPUT -d 10.0.2.2 -p tcp --dport $api_port -j REJECT --reject-with tcp-reset"
  "OUTPUT -d $host_ip -p udp --dport $udp_port -j DROP"
  "OUTPUT -d 10.0.2.2 -p udp --dport $udp_port -j DROP"
)
pids=()
cleanup() {
  for r in "${rules[@]}"; do emu iptables -D $r 2>/dev/null; done
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
  say "stopped; logs in $logs"
}
trap cleanup EXIT

call() { # method path [json], as the owner (the QA script)
  curl -ksS -X "$1" "https://127.0.0.1:$api_port$2" -H "Authorization: Bearer ${owner:-}" \
    -H 'content-type: application/json' ${3:+-d "$3"}
}

(cd "$root/hub" && cargo build -q -p camstead-hub) || exit 1
(cd "$root/cloud" && cargo build -q -p camstead-local --bin camstead-cloud) || exit 1
(cd "$root/cloud" && make -s ddb-local) || exit 1
adb -s "$dev" root >/dev/null && sleep 2 && adb -s "$dev" wait-for-device

"$turnserver" -n --log-file=stdout --simple-log --listening-ip="$host_ip" \
  --relay-ip="$host_ip" --listening-port=3478 --min-port=49160 --max-port=49200 \
  --use-auth-secret --static-auth-secret="$secret" --realm=camstead.test \
  --fingerprint --no-cli --no-tls --no-dtls >"$logs/coturn.log" 2>&1 &
pids+=($!)
DYNAMODB_ENDPOINT=http://localhost:8000 PORT=$cloud_port TABLE_SUFFIX="qa-$$" CAMSTEAD_DEV=1 \
  RUST_LOG=info RELAY_COTURN_URLS="turn:$host_ip:3478?transport=udp" \
  RELAY_COTURN_SECRET="$secret" RELAY_USAGE_FILE="$usage" RELAY_POLL_SECS=3600 \
  "$cloud" >"$logs/cloud.log" 2>&1 &
pids+=($!)
printf 'rtspTransports: [tcp]\nhls: no\nwebrtc: no\nsrt: no\nrtmp: no\npaths:\n  all_others:\n' >"$logs/mediamtx.yml"
(cd "$logs" && exec "$mediamtx" mediamtx.yml >"$logs/mediamtx.log" 2>&1) &
pids+=($!)
sleep 1
ffmpeg -hide_banner -loglevel error -re -f lavfi -i testsrc2=size=896x512:rate=10 \
  -c:v libx264 -preset ultrafast -tune zerolatency -g 10 -pix_fmt yuv420p \
  -f rtsp rtsp://127.0.0.1:8554/qa >"$logs/ffmpeg.log" 2>&1 &
pids+=($!)
mkdir -p "$data"
RUST_LOG=info,str0m=warn CAMSTEAD_RELAY_STATUS_SECS=5 "$hub" --data-dir "$data" \
  --port $api_port --udp-port $udp_port --cloud-url "http://$host_ip:$cloud_port" \
  run >"$logs/hub.log" 2>&1 &
pids+=($!)
sleep 5

# The owner (this script) pairs, adds the camera, invites the phone as a member.
console=$("$hub" --data-dir "$data" --port $api_port pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
code=$(printf '%s' "$console" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(call POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | jq -r .token)
[ -n "$owner" ] && [ "$owner" != null ] || { say "the owner couldn't pair"; exit 1; }
call POST /v1/cameras '{"brand":"rtsp","host":"","username":"qa","password":"test-pattern","name":"Test pattern","mainUrl":"rtsp://127.0.0.1:8554/qa"}' >/dev/null
link=$(call POST /v1/invites '{"role":"member","scope":{"all":true},"expiresInMinutes":60}' | jq -r .uri)
hub_id=$(call GET /v1/hub | jq -r .id)
case "$link" in camstead://*) ;; *) say "no invite: $link"; exit 1 ;; esac
say "hub $hub_id with its helper and coturn on $host_ip; invite for a member"

cd "$root/app"
"$root/app/tool/capture_shots.sh" "$dev" "$out" integration_test/relay_test.dart \
  --dart-define=PAIR_URI="$link" 2>&1 | while IFS= read -r line; do
  printf '%s\n' "$line"
  case "$line" in
    *"CAMSTEAD_STEP block"*)
      for r in "${rules[@]}"; do emu iptables -I $r; done
      say "the hub's API and media ports are blocked: only the helper and coturn remain"
      ;;
    *"CAMSTEAD_STEP limit"*)
      # 1.05 GB: past the free 1 GB, inside the 100 MB control budget.
      printf '{"%s": 1050000000}' "$hub_id" >"$usage"
      curl -fsS -X POST "http://127.0.0.1:$cloud_port/_local/relay/poll" >/dev/null
      say "the home is past its free allowance (1.05 GB)"
      ;;
    *"CAMSTEAD_STEP home"*)
      for r in "${rules[@]}"; do emu iptables -D $r 2>/dev/null; done
      say "back on the home network"
      ;;
  esac
done
status=${PIPESTATUS[0]}
# The hub logs the path each remote session took (relayed=true: coturn).
grep -h "remote session path\|relayed video refused" "$logs/hub.log" | sed 's/\x1b\[[0-9;]*m//g'
exit "$status"
