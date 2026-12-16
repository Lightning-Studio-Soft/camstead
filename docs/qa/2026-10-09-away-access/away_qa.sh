#!/usr/bin/env bash
# Phase 2b on an emulator: the app away from home through the owner's VPN,
# then through a self-hosted helper (camstead-helper + coturn), with
# Camstead's servers never involved. Runs
# app/integration_test/away_access_test.dart and plays "away" with iptables
# inside the (rooted, google_apis) emulator; the app has no test switches.
#
#   cd app && nix develop .. -c ../docs/qa/2026-10-09-away-access/away_qa.sh \
#     emulator-5556 <hub data dir> <out dir>
#
# HOST_IP is this machine's LAN address (default: the first one). The hub
# advertises 10.0.2.2:8443 as its "VPN" address: that's how an emulator
# reaches its host, standing in for a Tailscale IP. Nothing listens beyond
# this machine; the TURN secret is random per run and never printed.
# A hub that already has an owner needs TOKEN=<an owner's or admin's device
# token>: the app then pairs with a member link from POST /v1/pairing-codes.
set -u
dev=$1 data=$2 out=$3
root=$(cd "$(dirname "$0")/../../.." && pwd)
host_ip=${HOST_IP:-$(ip -4 -o addr show scope global | awk '{print $4}' | cut -d/ -f1 | head -1)}
logs=$(mktemp -d)
hub="$root/hub/target/debug/camstead-hub"
helper="$root/cloud/target/debug/camstead-helper"
turnserver=${TURNSERVER:-turnserver}
secret=$(head -c 24 /dev/urandom | base64 | tr -d '/+=')
say() { printf '%s %s\n' "$(date +%T)" "$*"; }
emu() { adb -s "$dev" shell "$@"; }

rules=(
  "OUTPUT -d $host_ip -p tcp --dport 8443 -j REJECT --reject-with tcp-reset"
)
helper_rules=(
  "OUTPUT -d 10.0.2.2 -p tcp --dport 8443 -j REJECT --reject-with tcp-reset"
  "OUTPUT -d $host_ip -p udp --dport 8555 -j DROP"
)
pids=()
cleanup() {
  for r in "${rules[@]}" "${helper_rules[@]}"; do emu iptables -D $r 2>/dev/null; done
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
  say "stopped; logs in $logs"
}
trap cleanup EXIT

(cd "$root/hub" && cargo build -q -p camstead-hub) || exit 1
(cd "$root/cloud" && cargo build -q -p camstead-selfhost) || exit 1
adb -s "$dev" root >/dev/null && sleep 2 && adb -s "$dev" wait-for-device

PORT=8790 DATA_DIR="$logs/helper" "$helper" >"$logs/helper.log" 2>&1 &
pids+=($!)
"$turnserver" -n --log-file=stdout --simple-log --listening-ip="$host_ip" \
  --relay-ip="$host_ip" --listening-port=3478 --min-port=49160 --max-port=49200 \
  --use-auth-secret --static-auth-secret="$secret" --realm=camstead.test \
  --fingerprint --no-cli --no-tls --no-dtls --verbose >"$logs/coturn.log" 2>&1 &
pids+=($!)
RUST_LOG=info,str0m=warn "$hub" --data-dir "$data" \
  --cloud-url "http://$host_ip:8790" --advertise 10.0.2.2:8443 \
  --stun "$host_ip:3478" --turn "$host_ip:3478" --turn-secret "$secret" \
  run >"$logs/hub.log" 2>&1 &
pids+=($!)
sleep 4
curl -fsS "http://$host_ip:8790/health" >/dev/null || { say "helper down"; exit 1; }
# A console code pairs only the hub's first device (TOKEN: see the top).
if [ -n "${TOKEN:-}" ]; then
  link=$(curl -sk -X POST https://127.0.0.1:8443/v1/pairing-codes -H "Authorization: Bearer $TOKEN" |
    grep -o 'camstead://pair?[^"]*' | head -1)
else
  link=$("$hub" --data-dir "$data" --advertise 10.0.2.2:8443 pair 2>/dev/null |
    grep -o 'camstead://pair?[^ ]*' | head -1)
fi
case "$link" in *"&x=10.0.2.2:8443"*) ;; *) say "no VPN address in the link"; exit 1 ;; esac
say "helper, coturn and hub up; host $host_ip"

for r in "${rules[@]}"; do emu iptables -I $r; done
say "home network blocked for the app: the API answers only on 10.0.2.2"

cd "$root/app"
"$root/app/tool/capture_shots.sh" "$dev" "$out" integration_test/away_access_test.dart \
  --dart-define=PAIR_URI="$link" ${REQUIRE_VIDEO:+--dart-define=REQUIRE_VIDEO=true} 2>&1 |
  while IFS= read -r line; do
    printf '%s\n' "$line"
    case "$line" in
      *"CAMSTEAD_STEP block_vpn"*)
        for r in "${helper_rules[@]}"; do emu iptables -I $r; done
        say "VPN address and hub video port blocked: only the helper and TURN remain"
        ;;
    esac
  done
status=${PIPESTATUS[0]}
turn() { grep -c "$1" "$logs/coturn.log"; }
say "coturn: $(turn 'ALLOCATE processed, success') allocations," \
  "$(turn 'CREATE_PERMISSION processed, success') permissions," \
  "$(turn 'CHANNEL_BIND processed, success') channel binds," \
  "$(turn '401') challenges (a wrong secret would also fail every allocation)"
grep -o 'usage: realm=<[^>]*>, username=<[0-9]*:[^>]*>, rp=[0-9]*, rb=[0-9]*, sp=[0-9]*, sb=[0-9]*' "$logs/coturn.log" |
  sed 's/username=<\([0-9]*\):[^>]*>/username=<\1:device>/' | tail -3
exit "$status"
