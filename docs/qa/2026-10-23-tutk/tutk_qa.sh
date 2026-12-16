#!/usr/bin/env bash
# TUTK cameras at home (ADR 0082), against fakes only, in a private network
# namespace of the script's own (`unshare -rn`, as the Matter QA): only the
# loopback and one dummy link (10.77.0.0/24), so nothing reaches the home
# network, a real camera or any ThroughTek server.
#
#   1. camstead-tutk's own tests (go2rtc's TransCode, XXTEA and key vectors,
#      pion's PRF and a record sealed by go2rtc's suite), then its DTLS
#      against pion/dtls v3.0.10 with go2rtc's 0xCCAC suite, both ways, and
#      TLS_PSK_WITH_AES_128_CBC_SHA256 both ways (the talk channel), with
#      and without a cookie; a wrong ENR never connects;
#   2. go2rtc's own clients (unchanged, MIT; `interop/`) against the fakes:
#      its Wyze client on the three fake Wyze cameras (plain with a DTLS
#      cookie, CC51, plain), its TUTK and miss client on the fake Xiaomi
#      camera (sessions 16 and 25);
#   3. Wyze at home through a fresh `qa` hub: the fake Wyze cloud hands out
#      the cameras' UID, ENR, MAC and address; the Cam v3, the 2K Video
#      Doorbell v2 (CC51) and the Video Doorbell (the older resolution
#      command) added with localVideo and talk; 20 s soaks with sound in
#      headless Chrome with no yes and nothing asked of Wyze's live view;
#      the resolution each asked for; talk: a 600 Hz tone from a headless
#      viewer (`live_probe`) heard at the camera; the camera unplugged:
#      no video and still nothing from Wyze's cloud, then the owner's yes:
#      Wyze's Kinesis live view; plugged back: home again;
#   4. Xiaomi's miss over TUTK (session 25) through the same hub: the fake
#      Xiaomi cloud names TUTK and the UID, a key on every connect, 20 s
#      soaks with sound (H.264, which headless Chrome plays; Opus as A-law;
#      H.265 over TUTK is go2rtc's client's in step 2 and the crate's tests);
#   5. nothing secret in the hub's log or in the clear in its database.
#
# From the repo root:
#   nix develop .#rust -c docs/qa/2026-10-23-tutk/tutk_qa.sh <out>
# Go (nixpkgs) builds the interop tool; GO=<path to go> picks another one.
set -uo pipefail
OUT=${1:?the output folder}
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
HERE=$ROOT/docs/qa/2026-10-23-tutk
PRIV=$HERE/private/run
PORT=19910 UDP=19911 DEV=19912 WZ=19920 WZCTL=19921 XM=19930 TUTK=19940
HUB_IP=10.77.0.1
WYZE_IPS=10.77.0.11,10.77.0.12,10.77.0.13
XIAOMI_IP=10.77.0.21

if [ -z "${TUTK_QA_NETNS:-}" ]; then
  mkdir -p "$OUT" "$PRIV"
  OUT=$(cd "$OUT" && pwd)
  # Built first, with the network; nothing is fetched inside.
  (cd "$ROOT/hub" &&
    cargo build -q -p camstead-hub --features qa &&
    cargo build -q -p camstead-hub --features qa --example live_probe &&
    cargo build -q -p camstead-tutk --example dtls_peer &&
    cargo build -q -p camstead-wyze --features fake --example fake_wyze &&
    cargo build -q -p camstead-xiaomi --features fake --example fake_xiaomi &&
    cargo test -q -p camstead-tutk --no-run) || exit 1
  GO=${GO:-$(command -v go || true)}
  [ -n "$GO" ] || GO=$(nix build --no-link --print-out-paths nixpkgs#go)/bin/go
  (cd "$HERE/interop" && CGO_ENABLED=0 GOTOOLCHAIN=local GOFLAGS=-modcacherw "$GO" build -o "$PRIV/interop" .) || exit 1
  exec unshare -rn env TUTK_QA_NETNS=1 "$0" "$OUT"
fi

ip link set lo up
ip link add d0 type dummy
ip addr add "$HUB_IP/24" dev d0
for a in ${WYZE_IPS//,/ } "$XIAOMI_IP"; do ip addr add "$a/24" dev d0; done
ip link set d0 up
ip route add default dev d0

rm -rf "$PRIV/hub" "$PRIV"/chrome-*
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
fails=0
check() { if [ "$1" = 0 ]; then say "ok: $2"; else say "FAILED: $2"; fails=$((fails + 1)); fi; }
add() { curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' --data-binary @-; }
soak() { # stream seconds: headless Chrome on the hub's console; the last second's report
  local stream=$1 secs=$2 chrome tmp
  tmp=$(mktemp -d /dev/shm/cstutk.XXXX)
  TMPDIR=$tmp google-chrome-stable --headless=new --no-sandbox --disable-gpu --no-first-run \
    --user-data-dir="$tmp/profile" --autoplay-policy=no-user-gesture-required \
    "http://127.0.0.1:$DEV/?soak=$stream&seconds=$secs&audio=1&camera=$cam" > "$PRIV/chrome-$stream-$(ms).log" 2>&1 &
  chrome=$!
  pids+=($chrome)
  sleep $((secs + 10))
  kill "$chrome" 2> /dev/null
  sleep 1
  rm -rf "$tmp"
  sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | sed -n 's/.*dev report report=//p' | grep '"soak"' | grep -v '"done"' |
    jq -c --arg s "$stream" --arg c "$cam" 'select(.soak == $s and .camera == $c)' | tail -1
}
start_qa_hub() {
  RUST_LOG=info,str0m=warn,camstead_tutk=debug,camstead_wyze=debug "$ROOT/hub/target/debug/camstead-hub" \
    --data-dir "$PRIV/hub" --no-cloud --port "$PORT" --udp-port "$UDP" --dev-http "127.0.0.1:$DEV" run \
    > "$PRIV/hub.log" 2>&1 &
  pids+=($!)
  for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
  local link code
  link=$("$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hub" --port "$PORT" pair 2>/dev/null |
    grep -o 'camstead://pair?[^ ]*' | head -1)
  code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
  owner=$(hub POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | jq -r .token)
  [ -n "$owner" ] && [ "$owner" != null ] || fail "the owner couldn't pair"
}
until_status() { # camera status seconds
  for _ in $(seq 1 $(($3 * 2))); do [ "$(hub GET "/v1/cameras/$1" | jq -r .status)" = "$2" ] && return 0; sleep 0.5; done
  return 1
}
tutk() { curl -sS -X "$1" "http://127.0.0.1:$WZCTL$2"; }
cloud() { curl -sS -X "$1" "http://127.0.0.1:$WZ$2"; }
# The fakes' made-up keys (camstead_wyze::fake::camera::HOMES, camstead_wyze::fake).
EMAIL=owner@example.com PASS=Fake-wyze-pass-1 KEYID=fake-key-id-0001 APIKEY=not-a-real-wyze-api-key-0000000001
CAMS=("FAKE0000CAM1 FAKEWYZEUID000000001 Fake-Wyze-ENR-not-real-0000000001 WYZE_CAKP2JFUS 10.77.0.11"
  "FAKE0000DB02 FAKEWYZEUID000000002 Fake-Wyze-ENR-not-real-0000000002 HL_DB2 10.77.0.12"
  "FAKE0000DB13 FAKEWYZEUID000000003 Fake-Wyze-ENR-not-real-0000000003 WYZEDB3 10.77.0.13")
auth_key() { # enr mac: go2rtc's CalculateAuthKey
  printf '%s%s' "$1" "${2^^}" | sha256sum | cut -c1-12 | tr a-f A-F | basenc --base16 -d | base64 | tr '+/=' 'Z9A'
}

say "the hub: $(cd "$ROOT" && git log -1 --format='%h'); go2rtc c245815 and pion/dtls v3.0.10 in interop/"
say "the network: $(ip -br addr | tr -s ' ' | tr '\n' ';')"

say ""
say "### 1. camstead-tutk: vectors, DTLS against pion"
(cd "$ROOT/hub" && cargo test -q --offline -p camstead-tutk 2>&1) > "$PRIV/tutk-tests.log"
r=$?
say "cargo test -p camstead-tutk: $(grep -E '^test result' "$PRIV/tutk-tests.log" | tr '\n' ' ')"
check $r "the crate's tests: go2rtc's TransCode, XXTEA and key vectors, pion's PRF, go2rtc's sealed record, the fake devices"
PEER=$ROOT/hub/target/debug/examples/dtls_peer
ENR=fake-enr-0022
for suite in ccac cbc; do
  "$PRIV/interop" dtls-server -listen "$HUB_IP:19901" -enr "$ENR" -suite "$suite" -n 1 > "$PRIV/pion-server.json" 2> /dev/null &
  p=$!
  sleep 0.5
  mine=$(timeout 20 "$PEER" connect "$HUB_IP:19901" "$ENR" "$suite" 'hello from camstead')
  wait $p
  say "camstead's client, pion's server ($suite): $mine / pion: $(cat "$PRIV/pion-server.json")"
  [ "$(jq -r .got <<< "$mine")" = 'echo:hello from camstead' ] && [ "$(jq -r .handshake "$PRIV/pion-server.json")" = true ]
  check $? "camstead's DTLS client with pion's $suite server"
  for verify in noverify verify; do
    timeout 20 "$PEER" listen "$HUB_IP:19902" "$ENR" "$suite" "$verify" > "$PRIV/rust-server.json" 2> /dev/null &
    p=$!
    sleep 0.5
    theirs=$("$PRIV/interop" dtls-client -addr "$HUB_IP:19902" -enr "$ENR" -suite "$suite" -msg 'hello from pion')
    wait $p
    say "pion's client, camstead's server ($suite, $verify): $theirs / camstead: $(cat "$PRIV/rust-server.json")"
    [ "$(jq -r .got <<< "$theirs")" = 'echo:hello from pion' ]
    check $? "pion's $suite client with camstead's DTLS server ($verify)"
  done
done
"$PRIV/interop" dtls-server -listen "$HUB_IP:19901" -enr another-enr -suite ccac -n 1 > /dev/null 2>&1 &
p=$!
sleep 0.5
mine=$(timeout 20 "$PEER" connect "$HUB_IP:19901" "$ENR" ccac x)
kill $p 2> /dev/null
say "a wrong ENR: $mine"
[ "$(jq -r .handshake <<< "$mine")" = false ]
check $? "another ENR's key never connects"

say ""
say "### 2. go2rtc's own clients against the fakes"
"$ROOT/hub/target/debug/examples/fake_wyze" --port "$WZ" --mfa none --tutk "$WYZE_IPS" --tutk-port "$TUTK" --tutk-control "$WZCTL" \
  > "$PRIV/fake-wyze.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 40); do curl -s -o /dev/null "http://127.0.0.1:$WZCTL/tutk" && break; sleep 0.25; done
for c in "${CAMS[@]}"; do
  read -r mac uid enr model ip <<< "$c"
  r=$(timeout 40 "$PRIV/interop" wyze -url "wyze://$ip:$TUTK?uid=$uid&enr=$enr&mac=$mac&model=$model&dtls=true" -seconds 4 -talk 2>&1 | tail -1)
  say "go2rtc's Wyze client, $model: $r"
  [ "$(jq '.connected and .packets.H264 > 20 and ([.packets[]] | length) == 2' <<< "$r")" = true ]
  check $? "go2rtc's Wyze client plays the fake $model (video and sound) and talks"
done
st=$(tutk GET /tutk)
say "the fakes: $(jq -c 'to_entries | map({(.key): (.value | {discoveries, sessions, challengesAccepted, frameSizes, speakers, talkFrames})}) | add' <<< "$st")"
[ "$(jq '[.[] | .challengesAccepted >= 1 and .speakers >= 1 and .talkFrames >= 45] | all' <<< "$st")" = true ] &&
  [ "$(jq -c '.FAKE0000DB02.frameSizes' <<< "$st")" = '[3]' ]
check $? "every challenge answered (statuses 3, 6, 1), the doorbell asked 2K, talk heard"
"$ROOT/hub/target/debug/examples/fake_xiaomi" "127.0.0.1:$XM" "$XIAOMI_IP:19931" h264 opus udp "tutk:$XIAOMI_IP:$TUTK:25" \
  > "$PRIV/fake-xiaomi.log" 2>&1 &
xpid=$!
pids+=($xpid)
XIAOMI_KEYS=$PRIV/xiaomi-keys.json
for v in 16 25; do
  rm -f "$XIAOMI_KEYS"
  vp=$((19950 + v / 10))
  XIAOMI_QA_KEYS=$XIAOMI_KEYS "$ROOT/hub/target/debug/examples/fake_xiaomi" 127.0.0.1:19932 "$XIAOMI_IP:19933" h265 pcma udp \
    "tutk:$XIAOMI_IP:$vp:$v" > "$PRIV/fake-xiaomi-$v.log" 2>&1 &
  p=$!
  for _ in $(seq 1 40); do [ -s "$XIAOMI_KEYS" ] && break; sleep 0.25; done
  r=$(timeout 40 "$PRIV/interop" xiaomi -host "$XIAOMI_IP:$vp" -uid "$(jq -r .uid "$XIAOMI_KEYS")" \
    -device-public "$(jq -r .devicePublic "$XIAOMI_KEYS")" -secret "$(jq -r .secret "$XIAOMI_KEYS")" -seconds 3 2>&1 | tail -1)
  kill $p 2> /dev/null
  say "go2rtc's TUTK and miss client, session $v: $r"
  [ "$(jq '.connected and .packets["5"] > 10 and .packets["1027"] > 10' <<< "$r")" = true ]
  check $? "go2rtc's miss over TUTK plays the fake Xiaomi camera, session $v"
done
rm -f "$XIAOMI_KEYS"

say ""
say "### 3. Wyze at home through a fresh qa hub"
export CAMSTEAD_QA_WYZE_CLOUD=http://127.0.0.1:$WZ/ CAMSTEAD_QA_XIAOMI_CLOUD=http://127.0.0.1:$XM CAMSTEAD_QA_XIAOMI_CS2_PORT=19931
export CAMSTEAD_QA_TUTK_PORT=$TUTK
start_qa_hub
body() { # channel → the preset's add body
  jq -cn --arg e "$EMAIL" --arg p "$PASS" --argjson ch "$1" --arg k "$KEYID" --arg a "$APIKEY" \
    '{preset:"wyze-cloud",host:"",username:$e,password:$p,channel:$ch,makerKey:{keyId:$k,apiKey:$a}}'
}
r=$(body null | add)
channels=$(jq -c '[.error.device.channels[] | {channel, name, model, localVideo: .capabilities.localVideo}]' <<< "$r")
say "the account's cameras: $channels"
declare -A ids
for name in "Front Porch" "Front Door" "Side Door"; do
  ch=$(jq --arg n "$name" '.[] | select(.name == $n) | .channel' <<< "$channels")
  c=$(body $((ch + 1)) | add)
  ids[$name]=$(jq -r .id <<< "$c")
  say "  $name: $(jq -c '{model, cloudVideo, capabilities: {localVideo: .capabilities.localVideo, talk: .capabilities.talk, cloudVideo: .capabilities.cloudVideo}}' <<< "$c")"
done
porch=${ids["Front Porch"]} door=${ids["Front Door"]} side=${ids["Side Door"]}
ok=0
for id in "$porch" "$door" "$side"; do
  [ "$(hub GET "/v1/cameras/$id" | jq '.capabilities.localVideo and .capabilities.talk and .cloudVideo == "ask"')" = true ] || ok=1
done
check $ok "three added at home: localVideo and talk, video through Wyze not asked"
code=$(curl -ksS -o /dev/null -w '%{http_code}' -X POST "$API/v1/cameras/$porch/live" -H "Authorization: Bearer $owner" \
  -H 'content-type: application/json' -d '{"stream":"sub","sdp":"v=0"}')
say "live view with no yes: HTTP $code (not 409 cloud_video_off)"
[ "$code" != 409 ]
check $? "live view isn't refused at home"
for pair in "$porch:sub:Cam v3 (plain, a DTLS cookie, 16-bit PCM)" "$porch:main:Cam v3, main" \
  "$door:main:Video Doorbell v2 (CC51, µ-law, 2K)" "$side:main:Video Doorbell (A-law, K10052)"; do
  cam=${pair%%:*} rest=${pair#*:} stream=${rest%%:*} kind=${rest#*:}
  last=$(soak "$stream" "${SOAK_SECS:-20}")
  say "$kind, $stream, the last second: $(jq -c '{second, frames, size, state, audio: (.audio | {packets, samples, concealed})}' <<< "${last:-{\}}")"
  [ "$(jq '.frames > 50 and .state == "connected" and .audio.packets > 300' <<< "${last:-{\}}")" = true ]
  check $? "at home, with sound: $kind ($stream)"
done
st=$(cloud GET /_fake/state)
[ "$(jq '.kvsViewers == 0 and (.streams | length) == 0' <<< "$st")" = true ]
check $? "nothing asked of Wyze's live view (no get-streams, no Kinesis viewer)"
st=$(tutk GET /tutk)
say "what the cameras were asked: $(jq -c 'to_entries | map({(.key): .value.frameSizes}) | add' <<< "$st")"
[ "$(jq '.FAKE0000CAM1.frameSizes | index(1) != null and index(0) != null' <<< "$st")" = true ] &&
  [ "$(jq '.FAKE0000DB02.frameSizes | index(3) != null' <<< "$st")" = true ]
check $? "the resolution by stream and model: 360p sub, 1080p main, the doorbell's 2K"
cam=$porch
before=$(jq .FAKE0000CAM1.talkFrames <<< "$st")
probe=$(TALK_HZ=600 TALK_SECS=8 "$ROOT/hub/target/debug/examples/live_probe" "$API" "$owner" "$cam" sub 12 h264 2>&1)
printf '%s\n' "$probe" | sed 's/^/  probe: /' | tee -a "$OUT/qa.txt"
sleep 1
st=$(tutk GET /tutk)
say "the porch camera's speaker: $(jq -c '.FAKE0000CAM1 | {speakers, talkFrames, talkSamples, talkHz}' <<< "$st")"
hz=$(jq .FAKE0000CAM1.talkHz <<< "$st")
[ "$(jq ".FAKE0000CAM1.talkFrames - $before > 300" <<< "$st")" = true ] && [ "$hz" -ge 570 ] && [ "$hz" -le 630 ]
check $? "talk at home: the viewer's 600 Hz tone heard at the camera ($hz Hz)"
tutk POST /tutk/FAKE0000CAM1/power/0
last=$(soak sub 12)
say "unplugged, video through Wyze off: $(jq -c '{frames, state}' <<< "${last:-{\}}")"
[ "$(jq '(.frames // 0) == 0' <<< "${last:-{\}}")" = true ] && [ "$(cloud GET /_fake/state | jq .kvsViewers)" = 0 ]
check $? "not at home and no yes: no video, nothing asked of Wyze"
hub PUT "/v1/cameras/$cam/cloud-video" '{"on":true}' > /dev/null
last=$(soak sub "${SOAK_SECS:-20}")
say "unplugged, the owner's yes: $(jq -c '{frames, state, audio: (.audio | {packets})}' <<< "${last:-{\}}") / the fake cloud: $(cloud GET /_fake/state | jq -c '{kvsViewers}')"
[ "$(jq '.frames > 50 and .audio.packets > 300' <<< "${last:-{\}}")" = true ] && [ "$(cloud GET /_fake/state | jq '.kvsViewers >= 1')" = true ]
check $? "the fallback: Wyze's Kinesis live view, only with the yes"
tutk POST /tutk/FAKE0000CAM1/power/1
sleep 15
kvs=$(cloud GET /_fake/state | jq .kvsViewers)
last=$(soak sub 12)
say "plugged back: $(jq -c '{frames, state}' <<< "${last:-{\}}"); Kinesis viewers $kvs → $(cloud GET /_fake/state | jq .kvsViewers)"
[ "$(jq '.frames > 30' <<< "${last:-{\}}")" = true ] && [ "$(cloud GET /_fake/state | jq .kvsViewers)" = "$kvs" ]
check $? "back at home first, the yes kept"

say ""
say "### 4. Xiaomi's miss over TUTK (session 25) through the hub"
XPASS=fake-mi-password-1
c=$(jq -cn --arg h "$XIAOMI_IP" --arg p "$XPASS" '{preset:"xiaomi",host:$h,username:"qa-xiaomi@example.com",password:$p,makerCloud:true}' | add)
cam=$(jq -r .id <<< "$c")
say "added: $(jq -c '{brand, model, capabilities: {audio: .capabilities.audio}, streams: [.streams[] | {id, codec, width, height}]}' <<< "$c")"
[ -n "$cam" ] && [ "$cam" != null ]
check $? "a Xiaomi camera Xiaomi's cloud names TUTK for, added with the opt-in"
for stream in sub main; do
  last=$(soak "$stream" "${SOAK_SECS:-20}")
  say "$stream, the last second: $(jq -c '{second, frames, size, state, audio: (.audio | {packets, samples, concealed})}' <<< "${last:-{\}}")"
  [ "$(jq '.frames > 50 and .state == "connected" and .audio.packets > 300' <<< "${last:-{\}}")" = true ]
  check $? "miss over TUTK, with sound (Opus as A-law): $stream"
done
say "the fake Xiaomi cloud: $(curl -sS "http://127.0.0.1:$XM/_qa/counts")"

say ""
secrets=("$PASS" "$APIKEY" "$XPASS")
for c in "${CAMS[@]}"; do
  read -r mac uid enr _ _ <<< "$c"
  secrets+=("$uid" "$enr" "$(auth_key "$enr" "$mac")")
done
secrets+=(FAKEXIAOMIUID0000001)
for secret in "${secrets[@]}"; do
  n=$(grep -c -F -- "$secret" "$PRIV/hub.log")
  [ "$n" = 0 ] || say "found in the hub's log: a ${#secret}-character secret, $n times"
done
args=()
for secret in "${secrets[@]}"; do args+=(-e "$secret"); done
[ "$(grep -c -F "${args[@]}" "$PRIV/hub.log")" = 0 ]
check $? "no UID, ENR, auth key, password or API key in the hub's log"
sqlite3 "$PRIV/hub/hub.db" .dump > "$PRIV/hub.dump"
# The Mi account's password is a Xiaomi camera's password (ADR 0060,
# sealed in Phone only): left out here. Everything TUTK isn't kept at all.
dbargs=()
for secret in "${secrets[@]}"; do [ "$secret" = "$XPASS" ] || dbargs+=(-e "$secret"); done
[ "$(grep -c -F "${dbargs[@]}" "$PRIV/hub.dump")" = 0 ]
check $? "nor in the hub's database (no UID, ENR or auth key: read from the maker each time, never kept)"
for id in "$porch" "$door" "$side" "$cam"; do hub DELETE "/v1/cameras/$id" > /dev/null; done

say ""
say "failures: $fails"
exit "$fails"
