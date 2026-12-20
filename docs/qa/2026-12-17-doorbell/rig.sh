#!/usr/bin/env bash
# The QA hub for ring timings (README.md): a fake Dahua doorbell (VTO) whose
# RTSP port is mediamtx serving ffmpeg's test pattern, and a hub that uses the
# dev helper. Nothing here is a real camera or a real home.
#   rig.sh start [fresh] | stop | ring | event      (RUN=<folder>, default ./private/run)
# The owner's token and the app's invite stay in $RUN/*.secret, never printed.
# BIN=<folder> with camstead-hub and examples/fake_dahua (default: hub/target/debug).
# HUB_LOG=<RUST_LOG> for the hub (default: info, media errors only).
set -u
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../../.." && pwd)
R=${RUN:-$here/private/run}; H=${BIN:-$root/hub/target/debug}; mkdir -p "$R"
HELPER=${HELPER:-https://api-dev.mycamstead.com}
FAKE=18790; RTSP=18792; HUB=18751; UDP=18761
stop() { for p in "$R"/*.pid; do [ -f "$p" ] && kill "$(cat "$p")" 2>/dev/null; rm -f "$p"; done; }
case ${1:-} in
stop) stop ;;
ring) curl -s -X POST --data 'Code=CallNoAnswered;action=Pulse;index=0' "http://127.0.0.1:$FAKE/_fake/event"
  echo "ring $(date +%s.%N)" ;;
event) curl -s -X POST --data 'Code=SmartMotionHuman;action=Pulse;index=0' "http://127.0.0.1:$FAKE/_fake/event"
  echo "event $(date +%s.%N)" ;;
start)
  stop
  [ "${2:-}" = fresh ] && rm -rf "$R/hub" "$R"/*.secret
  mkdir -p "$R/hub"
  printf 'logLevel: warn\nrtspAddress: :%s\nrtpAddress: :18794\nrtcpAddress: :18795\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\napi: no\nmetrics: no\npprof: no\nplayback: no\npaths:\n  all_others:\n' "$RTSP" > "$R/mediamtx.yml"
  (cd "$R" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$R/mediamtx.log" 2>&1 < /dev/null & echo $! > "$R/mediamtx.pid"
  # mediamtx may be fetched first: wait for its port, or ffmpeg finds no server.
  for _ in $(seq 120); do (exec 3<>/dev/tcp/127.0.0.1/$RTSP) 2>/dev/null && break; sleep 0.5; done
  # The pattern starts again if mediamtx drops it (a busy machine starves ffmpeg:
  # "Broken pipe" after a minute or two, then every DESCRIBE gets a 404).
  (trap 'kill $c 2>/dev/null; exit' TERM
   while :; do
     ffmpeg -nostdin -loglevel error -re -f lavfi -i testsrc2=size=640x360:rate=10 -c:v libx264 -preset ultrafast \
       -tune zerolatency -g 10 -keyint_min 10 -sc_threshold 0 -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$RTSP/cam/realmonitor" & c=$!
     wait $c; echo "ffmpeg ended $(date +%T), again"; sleep 1
   done) >> "$R/ffmpeg.log" 2>&1 < /dev/null & echo $! > "$R/ffmpeg.pid"
  "$H/examples/fake_dahua" --port $FAKE --rtsp-port $RTSP --class VTO > "$R/vto.log" 2>&1 < /dev/null & echo $! > "$R/vto.pid"
  RUST_LOG=${HUB_LOG:-info,str0m=warn,camstead_media=error} "$H/camstead-hub" --data-dir "$R/hub" --port $HUB --udp-port $UDP \
    --cloud-url "$HELPER" run > "$R/hub.log" 2>&1 < /dev/null & echo $! > "$R/hub.pid"
  for _ in $(seq 60); do curl -sk -o /dev/null https://127.0.0.1:$HUB/v1/hub && break; sleep 0.5; done
  if [ ! -f "$R/owner.secret" ]; then
    link=$("$H/camstead-hub" --data-dir "$R/hub" --port $HUB pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
    code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
    curl -ksS -X POST https://127.0.0.1:$HUB/v1/pair -H 'content-type: application/json' \
      -d "{\"code\":\"$code\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | grep -o '"token":"[^"]*"' | cut -d'"' -f4 | tr -d '\n' > "$R/owner.secret"
    call() { curl -ksS -X "$1" "https://127.0.0.1:$HUB$2" -H "Authorization: Bearer $(cat "$R/owner.secret")" -H 'content-type: application/json' ${3:+-d "$3"} < /dev/null; }
    call POST /v1/cameras "{\"brand\":\"dahua\",\"host\":\"127.0.0.1:$FAKE\",\"username\":\"admin\",\"password\":\"fake-dahua-pass\",\"name\":\"Front Door\"}" > /dev/null
    call POST /v1/invites '{"role":"admin","expiresInMinutes":600}' | grep -o '"uri":"[^"]*"' | cut -d'"' -f4 | tr -d '\n' > "$R/invite.secret"
  fi
  echo started ;;
*) echo "start [fresh] | stop | ring | event"; exit 2 ;;
esac
