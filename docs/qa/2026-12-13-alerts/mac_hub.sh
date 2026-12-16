#!/bin/zsh -l
# The QA hub, two fake Dahua cameras and the stand-in relay, on the Mac (README.md):
#   mac_hub.sh start [fresh]   (fresh: a new hub, nobody paired)
#   mac_hub.sh stop
# Front Door is a video doorbell (visitor + person), Backyard a smart camera.
# APNS_KEYS=<folder with AuthKey_*.p8>. Logs and pids in qa/run/. The owner's token and the app's invite stay in
# qa/run/*.secret (never printed).
cd ~/camstead-qa || exit 1
R=qa/run; H=hub/target/debug; mkdir -p $R
stop() {
  for p in $R/*.pid(N); do kill $(cat $p) 2>/dev/null; rm -f $p; done
}
case $1 in
stop) stop; exit 0 ;;
start)
  : "${APNS_KEYS:?set APNS_KEYS to the folder with your AuthKey_<id>.p8}"
  stop
  [ "$2" = fresh ] && rm -rf $R/hub $R/*.secret
  mkdir -p $R/hub
  nohup $H/examples/fake_dahua --port 18680 --rtsp-port 18682 --class IPC > $R/ipc.log 2>&1 < /dev/null & echo $! > $R/ipc.pid
  nohup $H/examples/fake_dahua --port 18690 --rtsp-port 18692 --class VTO > $R/vto.log 2>&1 < /dev/null & echo $! > $R/vto.pid
  nohup python3 docs/qa/2026-12-13-alerts/relay.py $(cat qa/sim.udid) 8799 $PWD/qa/apns_send "$APNS_KEYS" > $R/relay.log 2>&1 < /dev/null & echo $! > $R/relay.pid
  RUST_LOG=info,str0m=warn,camstead_media=error nohup $H/camstead-hub --data-dir $R/hub --port 18451 --udp-port 18561 \
    --cloud-url http://127.0.0.1:8799 --dev-http 127.0.0.1:8183 run > $R/hub.log 2>&1 < /dev/null & echo $! > $R/hub.pid
  for i in {1..40}; do curl -sk -o /dev/null https://127.0.0.1:18451/v1/hub && break; sleep 0.5; done
  if [ ! -f $R/owner.secret ]; then
    link=$($H/camstead-hub --data-dir $R/hub --port 18451 --cloud-url http://127.0.0.1:8799 pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
    code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
    curl -ksS -X POST https://127.0.0.1:18451/v1/pair -H 'content-type: application/json' \
      -d "{\"code\":\"$code\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | grep -o '"token":"[^"]*"' | cut -d'"' -f4 | tr -d '\n' > $R/owner.secret
    call() { curl -ksS -X "$1" "https://127.0.0.1:18451$2" -H "Authorization: Bearer $(cat $R/owner.secret)" -H 'content-type: application/json' ${3:+-d "$3"} < /dev/null }
    for cam in "18690 Front Door" "18680 Backyard"; do
      call POST /v1/cameras "{\"brand\":\"dahua\",\"host\":\"127.0.0.1:${cam%% *}\",\"username\":\"admin\",\"password\":\"fake-dahua-pass\",\"name\":\"${cam#* }\"}" > /dev/null
    done
    call POST /v1/invites '{"role":"admin","expiresInMinutes":600}' | grep -o '"uri":"[^"]*"' | cut -d'"' -f4 | tr -d '\n' > $R/invite.secret
  fi
  echo started ;;
esac
