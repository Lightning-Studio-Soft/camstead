#!/usr/bin/env bash
# The QA hub and the two fake Dahua cameras on this machine, for the Android
# emulator (README.md). No relay: Android gets its alerts through UnifiedPush.
#   android_hub.sh start [fresh] | stop      (RUN=<folder>, default ./run; HUB_BIN=<another hub binary>, e.g. a release)
# Front Door is a video doorbell, Backyard a smart camera. The owner's token and
# the app's invite stay in $RUN/*.secret and are never printed.
root=$(cd "$(dirname "$0")/../../.." && pwd)
R=${RUN:-$PWD/run}; H=$root/hub/target/debug; HUB=${HUB_BIN:-$H/camstead-hub}; mkdir -p "$R"
stop() { for p in "$R"/*.pid; do [ -f "$p" ] && kill "$(cat "$p")" 2>/dev/null; rm -f "$p"; done; }
case $1 in
stop) stop ;;
start)
  stop
  [ "$2" = fresh ] && rm -rf "$R/hub" "$R"/*.secret
  mkdir -p "$R/hub"
  "$H/examples/fake_dahua" --port 18680 --rtsp-port 18682 --class IPC > "$R/ipc.log" 2>&1 < /dev/null & echo $! > "$R/ipc.pid"
  "$H/examples/fake_dahua" --port 18690 --rtsp-port 18692 --class VTO > "$R/vto.log" 2>&1 < /dev/null & echo $! > "$R/vto.pid"
  RUST_LOG=info,str0m=warn,camstead_media=error "$HUB" --data-dir "$R/hub" --port 18451 --udp-port 18561 \
    --dev-http 127.0.0.1:18183 run > "$R/hub.log" 2>&1 < /dev/null & echo $! > "$R/hub.pid"
  for _ in $(seq 40); do curl -sk -o /dev/null https://127.0.0.1:18451/v1/hub && break; sleep 0.5; done
  if [ ! -f "$R/owner.secret" ]; then
    link=$("$HUB" --data-dir "$R/hub" --port 18451 pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
    code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
    curl -ksS -X POST https://127.0.0.1:18451/v1/pair -H 'content-type: application/json' \
      -d "{\"code\":\"$code\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | grep -o '"token":"[^"]*"' | cut -d'"' -f4 | tr -d '\n' > "$R/owner.secret"
    call() { curl -ksS -X "$1" "https://127.0.0.1:18451$2" -H "Authorization: Bearer $(cat "$R/owner.secret")" -H 'content-type: application/json' ${3:+-d "$3"} < /dev/null; }
    for cam in "18690 Front Door" "18680 Backyard"; do
      call POST /v1/cameras "{\"brand\":\"dahua\",\"host\":\"127.0.0.1:${cam%% *}\",\"username\":\"admin\",\"password\":\"fake-dahua-pass\",\"name\":\"${cam#* }\"}" > /dev/null
    done
    call POST /v1/invites '{"role":"admin","expiresInMinutes":600}' | grep -o '"uri":"[^"]*"' | cut -d'"' -f4 | tr -d '\n' > "$R/invite.secret"
  fi
  echo started ;;
esac
