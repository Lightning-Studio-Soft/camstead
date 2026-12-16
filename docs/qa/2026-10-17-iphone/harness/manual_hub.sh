#!/bin/zsh
# manual_recording_test.dart on the iPhone needs "an isolated owner QA hub
# connected to the real camera" (PAIR_URI). This runs one on the Mac
# (--no-cloud, a fresh data dir in private/), adds the test camera as a
# Reolink as CAM_USER (default admin) with CAM_PASS (default empty: the
# factory login), from the environment (locked_run.sh sends them; the body
# goes on curl's stdin), clears the script's own pairing so the
# phone pairs as owner, runs the journey (journey.sh), then stops the hub
# and deletes its data. Ports: 18843 (UDP 18853, console 18883).
#   manual_hub.sh <name> [camera host]
set -u
name=$1; HOST=${2:?pass the camera address}
P=$HOME/dev/camstead/docs/qa/2026-10-17-iphone/private
H=$HOME/dev/camstead/hub/target/debug/camstead-hub
D=$P/manual_hub
rm -rf $D; mkdir -p $D
PORT=18843 UDP=18853 DEV=18883
API=https://127.0.0.1:$PORT
RUST_LOG=info,str0m=warn $H --data-dir $D --no-cloud --port $PORT --udp-port $UDP --dev-http 127.0.0.1:$DEV run > $P/$name.hub.log 2>&1 &
hubpid=$!
finish() { kill $hubpid 2>/dev/null; wait $hubpid 2>/dev/null; rm -rf $D; }
trap finish EXIT
for i in {1..60}; do curl -sk -o /dev/null $API/v1/hub && break; sleep 0.5; done
field() { grep -o "\"$1\":\"[^\"]*\"" | head -1 | cut -d'"' -f4; }
link=$($H --data-dir $D --port $PORT pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
code=$(print -r -- "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(curl -ksS -X POST $API/v1/pair -H 'content-type: application/json' \
  -d "{\"code\":\"$code\",\"deviceName\":\"QA script\",\"platform\":\"desktop\"}" | field token)
[[ -n $owner ]] || { echo "the script couldn't pair"; echo 90 > $P/$name.exit; exit 90; }
r=$(jq -cn --arg h $HOST '{brand:"reolink", host:$h, username:((env.CAM_USER // "") | if . == "" then "admin" else . end), password:(env.CAM_PASS // ""), name:"QA camera"}' |
  curl -ksS -X POST $API/v1/cameras -H "Authorization: Bearer $owner" -H 'content-type: application/json' -d @-)
cam=$(print -r -- "$r" | field id)
[[ -n $cam ]] || { echo "no camera: ${r[1,300]}"; echo 91 > $P/$name.exit; exit 91; }
for i in {1..60}; do
  st=$(curl -ksS $API/v1/cameras/$cam -H "Authorization: Bearer $owner" | field status)
  [[ $st == online ]] && break; sleep 0.5
done
echo "camera $cam: $st"
# The phone must be the hub's owner: remove the script's device.
$H --data-dir $D unpair --all
link=$($H --data-dir $D --port $PORT pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
[[ -n $link ]] || { echo "no pairing link"; echo 92 > $P/$name.exit; exit 92; }
print -r -- "pairing link for the phone: ${link%%\?*}?… (addresses: $(print -r -- "$link" | grep -o "[?&]a=[^&]*" | head -1))"
$P/journey.sh $name integration_test/manual_recording_test.dart --dart-define=PAIR_URI=$link
rc=$?
sed 's/\x1b\[[0-9;]*m//g' $P/$name.hub.log | grep -E "clip done|manual|capturing|no video|fell behind|rtsp: |no frames|pair" | tail -30
exit $rc
