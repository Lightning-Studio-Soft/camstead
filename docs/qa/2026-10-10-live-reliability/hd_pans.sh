#!/usr/bin/env bash
# Pans while an HD viewer watches: does the camera freeze? Needs the hub
# running with `--dev-http 127.0.0.1:8181` (debug logs for camstead_media and
# camstead_hub), headless Chrome on the Mac, and a paired device's token.
#
#   TOKEN=<device token> HUB_LOG=<hub log> hd_pans.sh <out> [pans]
#
# Each pan: 1 s at speed 32, then a stop, then 31 s of rest (the camera's
# recording ends, so the next pan starts a new one). Prints, per pan, how
# long the stop took, how far the camera went (about 1300 when it stops in
# time) and the longest gap in the hub's RTSP input over the next 25 s.
set -euo pipefail
OUT=$1; PANS=${2:-8}
MAC=${MAC:?set MAC=user@mac-host}
CAM=${CAM:-01a108b9-d043-728a-999a-bf36943c7418}
DEV=http://127.0.0.1:8181/dev/cameras/$CAM
API=https://127.0.0.1:8443/v1/cameras/$CAM
: "${TOKEN:?a paired device token}" "${HUB_LOG:?the log file of the running hub}"
mkdir -p "$OUT"

pos() { curl -s -m10 "$DEV/ptz" | sed -n 's/{"pan":\([0-9-]*\),.*/\1/p'; }
ptz() { curl -sk -m15 -o /dev/null -w '%{time_total}' -X POST -H "Authorization: Bearer $TOKEN" \
  -H 'content-type: application/json' -d "$1" "$API/ptz"; }

# The Mac reaches the hub's dev page through a reverse tunnel.
ssh -o BatchMode=yes -o ExitOnForwardFailure=yes -N -R 18181:127.0.0.1:8181 "$MAC" &
TUNNEL=$!
trap 'ssh -o BatchMode=yes "$MAC" "pkill -f user-data-dir=/tmp/csPans; rm -rf /tmp/csPans" || true; kill $TUNNEL 2>/dev/null || true' EXIT
sleep 2
ssh -o BatchMode=yes "$MAC" "rm -rf /tmp/csPans; open -na 'Google Chrome' --args --headless=new \
  --user-data-dir=/tmp/csPans --disable-features=WebRtcHideLocalIpsWithMdns \
  --autoplay-policy=no-user-gesture-required --no-first-run 'http://127.0.0.1:18181/?bench=main&n=1&audio=1'"
sleep 30

printf 'utc\tdir\tstop_s\tbefore\tafter\n' > "$OUT/pans.tsv"
for _ in $(seq 1 "$PANS"); do
  before=$(pos); [ "${before:-0}" -gt 3680 ] && dir=left || dir=right
  t=$(date -u +%T)
  ptz "{\"action\":\"move\",\"direction\":\"$dir\",\"speed\":32}" > /dev/null
  sleep 1
  st=$(ptz '{"action":"stop"}')
  sleep 3
  printf '%s\t%s\t%s\t%s\t%s\n' "$t" "$dir" "$st" "$before" "$(pos)" >> "$OUT/pans.tsv"
  sleep 31
done

tail -n +2 "$OUT/pans.tsv" | while IFS=$'\t' read -r utc dir st before after; do
  t0=$(date -u -d "$(date -u +%F) $utc" +%s)
  gap=$(sed 's/\x1b\[[0-9;]*m//g' "$HUB_LOG" | awk -v t0="$t0" '
    { ts = substr($1, 1, 19); gsub(/[-T:]/, " ", ts); t = mktime(ts, 1) }
    t >= t0 && t <= t0 + 25 && /rtsp in/ { for (i = 1; i <= NF; i++) if ($i ~ /^max_gap_ms=/) { v = substr($i, 12) + 0; if (v > m) m = v } }
    END { print m + 0 }')
  if [[ $before =~ ^[0-9]+$ && $after =~ ^[0-9]+$ ]]; then moved=$(( after - before )); moved=${moved#-}; else moved=?; fi
  verdict=ok; [ "$gap" -ge 2000 ] && verdict=FROZE
  printf '%s %-5s stop %5.2fs moved %4s max gap %5d ms %s\n' "$utc" "$dir" "$st" "$moved" "$gap" "$verdict"
done | tee "$OUT/results.txt"
