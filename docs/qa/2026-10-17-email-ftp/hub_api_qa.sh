#!/usr/bin/env bash
# Email alerts and FTP uploads through a fresh hub's API on a real
# camera (README here), from the repo root in `nix develop .#rust`, holding
# the shared camera lock:
#   app/tool/lock.sh camera docs/qa/2026-10-17-email-ftp/hub_api_qa.sh <out dir> <camera host> <sink address> [wait s]
# CAM_USER (default admin) and CAM_PASS: the camera's login (admin with an
# empty CAM_PASS: a reset camera's factory login).
# The sink address runs mac_sinks.sh's servers (the camera must reach them:
# a Mac on the camera's LAN).
#
# The hub (--no-cloud) adds the camera as a Reolink, then:
#   1. capabilities.cameraEmail and cameraFtp; GET email and ftp (no password
#      in either; saved as before-*.json);
#   2. the camera's email to the sink with a test login, the picture attached: read
#      back, its test mail plain and with STARTTLS; a stale revision and a bad
#      address refused;
#   3. the camera's FTP to the sink (FTPS, passive, qa/hub, the sub stream's
#      video): read back, its test upload;
#   4. the hub's own mail to a sink on this machine (plain, a test login on
#      127.0.0.1): its test mail; Away mode and a simulated person (the dev
#      console) mail with the camera's picture; motion isn't chosen;
#   5. [wait s]: both stay set to the sink for a real alert;
#   6. everything back through the API, GET equal to before-*.json; then,
#      with the hub stopped, the camera's raw GetEmailV20 and GetFtpV20
#      compared with what was saved before the first change (../private).
# One request at a time; never the siren. Mails and uploads with camera
# pictures stay in private/ and are deleted at the end (README). Ports: hub
# 18845 (UDP 18855, console 18885), the hub's mail sink 18926.
set -uo pipefail
OUT=${1:?out dir}
HOST=${2:?camera host}
SINK=${3:?the sink address (the Mac running mac_sinks.sh)}
WAIT=${4:-0}
PASS=${CAM_PASS-}
CAM_USER=${CAM_USER:-admin}
SINK_PASS=${SINK_PASS:-qa-pass-1234}
HUB_PASS=hub-qa-pass-5678
ROOT=$(git rev-parse --show-toplevel)
QA=$ROOT/docs/qa/2026-10-17-email-ftp
PRIV=$QA/private/hub
rm -rf "$PRIV"
mkdir -p "$PRIV/data" "$PRIV/mail" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=18845 UDP=18855 DEV=18885 SMTP=18926
API=https://127.0.0.1:$PORT
pids=()
cleanup() {
  [ -n "${cam:-}" ] && [ -n "${owner:-}" ] && hub DELETE "/v1/cameras/$cam" > /dev/null 2>&1
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
}
trap cleanup EXIT
: > "$OUT/hub_api.txt"
say() { printf '%s\n' "$*" | tee -a "$OUT/hub_api.txt"; }
failures=0
check() { # label condition…
  local label=$1; shift
  if "$@"; then say "ok    $label"; else say "FAIL  $label"; failures=$((failures + 1)); fi
}
hub() { # method path [json]: as the hub's owner
  curl -ksS -m 90 -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" -H 'content-type: application/json' ${3:+-d "$3"}
}
status() { # method path json: the HTTP status only
  curl -ksS -m 90 -o /dev/null -w '%{http_code}' -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" \
    -H 'content-type: application/json' -d "$3"
}
eq() { [ "$1" = "$2" ]; }
lacks() { ! grep -q -- "$1" <<< "$2"; }

# The hub's own mail goes here, on this machine.
SINK_EXPECT_PASS=$HUB_PASS python3 -I "$QA/sinks.py" smtp 127.0.0.1 $SMTP "$PRIV/mail" > "$PRIV/hub_smtp.log" 2>&1 &
pids+=($!)

(cd "$ROOT/hub" && cargo build -q -p camstead-hub) || exit 1
RUST_LOG=info,str0m=warn "$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/data" --no-cloud \
  --port $PORT --udp-port $UDP --dev-http 127.0.0.1:$DEV run > "$PRIV/hub.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
link=$("$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/data" --port $PORT pair 2>/dev/null |
  grep -o 'camstead://pair?[^ ]*' | head -1)
code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(hub POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | jq -r .token)
[ -n "$owner" ] && [ "$owner" != null ] || { say "the owner couldn't pair"; exit 1; }
body=$(jq -n --arg h "$HOST" --arg p "$PASS" --arg u "$CAM_USER" '{brand:"reolink",host:$h,username:$u,password:$p,name:"QA camera"}')
r=$(hub POST /v1/cameras "$body")
cam=$(printf '%s' "$r" | jq -r .id)
[ -n "$cam" ] && [ "$cam" != null ] || { say "no camera: $(printf '%s' "$r" | head -c 300)"; exit 1; }
say "camera $(printf '%s' "$r" | jq -r .model) $(printf '%s' "$r" | jq -r .firmware)"
check "capabilities.cameraEmail" eq "$(printf '%s' "$r" | jq .capabilities.cameraEmail)" true
check "capabilities.cameraFtp" eq "$(printf '%s' "$r" | jq .capabilities.cameraFtp)" true

E=/v1/cameras/$cam/email
F=/v1/cameras/$cam/ftp
raw=$(hub GET "$E")
check "GET email has no password" lacks '"password"' "$raw"
printf '%s' "$raw" | jq -S . > "$OUT/before-email.json"
raw=$(hub GET "$F")
check "GET ftp has no password" lacks '"password"' "$raw"
printf '%s' "$raw" | jq -S . > "$OUT/before-ftp.json"
say "before: email $(jq -c '{enabled, server, port, tls, hasPassword, attachment, intervalSeconds}' "$OUT/before-email.json")"
say "before: ftp $(jq -c '{enabled, server, port, security, transfer, hasPassword, folder, stream, content}' "$OUT/before-ftp.json")"

# --- 2. the camera's email ------------------------------------------------------
rev=$(jq -r .revision "$OUT/before-email.json")
weeks=$(jq -c '[.schedule[] | {trigger, hours: ("1" * 168)}]' "$OUT/before-email.json")
patch=$(jq -nc --arg r "$rev" --arg s "$SINK" --arg p "$SINK_PASS" --argjson w "$weeks" \
  '{revision:$r, enabled:true, server:$s, port:18925, tls:false, username:"camera@qa.test", password:$p,
    senderName:"QA camera", recipients:["owner@qa.test","",""], attachment:"picture", intervalSeconds:30, schedule:$w}')
check "a stale revision is refused (409)" eq "$(status PUT "$E" '{"revision":"0","enabled":true}')" 409
check "a bad address is refused (400)" eq "$(status PUT "$E" "{\"revision\":\"$rev\",\"recipients\":[\"not an address\",null,null]}")" 400
t0=$(date +%s%3N)
after=$(hub PUT "$E" "$patch")
say "PUT email (sink, test login, picture, 30 s, every detection): $(( $(date +%s%3N) - t0 )) ms"
check "the answer has no password" lacks "$SINK_PASS" "$after"
check "read back: the sink, plain, a password" eq "$(printf '%s' "$after" | jq -c '[.server, .port, .tls, .hasPassword]')" "[\"$SINK\",18925,false,true]"
check "read back: one recipient (masked)" eq "$(printf '%s' "$after" | jq -c '[.recipients[] | length > 0]')" '[true,false,false]'
check "read back: the picture every 30 s" eq "$(printf '%s' "$after" | jq -c '[.attachment, .intervalSeconds]')" '["picture",30]'
check "video isn't offered (its range)" eq "$(printf '%s' "$after" | jq -c .attachments)" '["none","picture"]'
say "  shown as: login $(printf '%s' "$after" | jq -r .username), recipient $(printf '%s' "$after" | jq -r '.recipients[0]')"
t0=$(date +%s%3N)
check "the camera's test mail (plain)" eq "$(hub POST "$E/test" | jq -c .)" '{"ok":true}'
say "  test: $(( $(date +%s%3N) - t0 )) ms"
rev=$(printf '%s' "$after" | jq -r .revision)
after=$(hub PUT "$E" "{\"revision\":\"$rev\",\"tls\":true}")
check "the camera's test mail (STARTTLS)" eq "$(hub POST "$E/test" | jq -c .)" '{"ok":true}'

# --- 3. the camera's FTP ------------------------------------------------------
frev=$(jq -r .revision "$OUT/before-ftp.json")
patch=$(jq -nc --arg r "$frev" --arg s "$SINK" --arg p "$SINK_PASS" \
  '{revision:$r, enabled:true, server:$s, port:18921, security:"ftps", transfer:"passive", username:"camera", password:$p,
    folder:"qa/hub", stream:"sub", content:"video"}')
check "a folder with .. is refused (400)" eq "$(status PUT "$F" "{\"revision\":\"$frev\",\"folder\":\"a/../b\"}")" 400
fafter=$(hub PUT "$F" "$patch")
check "the answer has no password" lacks "$SINK_PASS" "$fafter"
check "read back: the sink, FTPS, passive, qa/hub" eq \
  "$(printf '%s' "$fafter" | jq -c '[.server, .port, .security, .transfer, .folder, .hasPassword]')" "[\"$SINK\",18921,\"ftps\",\"passive\",\"qa/hub\",true]"
check "read back: the sub stream's video" eq "$(printf '%s' "$fafter" | jq -c '[.stream, .content]')" '["sub","video"]'
check "not cloud recording's" eq "$(printf '%s' "$fafter" | jq .cloudRecording)" null
t0=$(date +%s%3N)
check "the camera's test upload (FTPS)" eq "$(hub POST "$F/test" | jq -c .)" '{"ok":true}'
say "  test: $(( $(date +%s%3N) - t0 )) ms"

# --- 4. the hub's own mail ----------------------------------------------------
hreq=$(jq -nc --arg c "$cam" --arg p "$HUB_PASS" --argjson port $SMTP \
  '{enabled:true, server:"127.0.0.1", port:$port, security:"none", username:"hub@qa.test", password:$p,
    from:"hub@qa.test", recipients:["me@qa.test"], intervalSeconds:30, picture:true,
    cameras:[{cameraId:$c, kinds:["person"]}]}')
hsaved=$(hub PUT /v1/hub/email "$hreq")
check "hub email saved, password not shown" eq "$(printf '%s' "$hsaved" | jq -c '[.enabled, .hasPassword, (has("password"))]')" '[true,true,false]'
check "the hub's test mail" eq "$(hub POST /v1/hub/email/test | jq -c .)" '{"ok":true}'
hub PUT /v1/mode '{"mode":"away"}' > /dev/null
curl -sS -m 20 -X POST "http://127.0.0.1:$DEV/dev/cameras/$cam/simulate/motion?seconds=2" > /dev/null
sleep 3
curl -sS -m 20 -X POST "http://127.0.0.1:$DEV/dev/cameras/$cam/simulate/person?seconds=2" > /dev/null
for _ in $(seq 1 60); do grep -q "subject 'Person at QA camera'" "$PRIV/hub_smtp.log" && break; sleep 0.5; done
check "a person mails, with the camera's picture" grep -q "subject 'Person at QA camera', attachments: qa-camera-.*image/jpeg" "$PRIV/hub_smtp.log"
check "motion isn't chosen: no mail" lacks "Motion at QA camera" "$(cat "$PRIV/hub_smtp.log")"
check "the hub's login on its server" grep -q "AUTH PLAIN user 11 chars, password matches: true" "$PRIV/hub_smtp.log"
check "lastSentAt set" eq "$(hub GET /v1/hub/email | jq -c '[(.lastSentAt != null), .lastError]')" '[true,null]'
grep -E "AUTH|mail from" "$PRIV/hub_smtp.log" | sed 's/^/  hub sink: /' | tee -a "$OUT/hub_api.txt"
hub PUT /v1/mode '{"mode":"home"}' > /dev/null

# --- 5. a real alert ----------------------------------------------------------
if [ "$WAIT" -gt 0 ]; then
  say "both set to the sink for $WAIT s (a real alert from the camera mails and uploads)"
  sleep "$WAIT"
fi

# --- 6. back as it was ----------------------------------------------------------
# A camera busy with a real alert can miss a request (camera_offline): then
# it's read again and, if it isn't back yet, written again from that read.
put_back() { # path before.json jq-fields after.json
  local cur
  for try in 1 2 3; do
    cur=$(hub GET "$1")
    if printf '%s' "$cur" | jq -e .revision > /dev/null 2>&1; then
      if [ "$(printf '%s' "$cur" | jq -S .)" = "$(jq -S . "$2")" ]; then break; fi
      hub PUT "$1" "$(jq -c --arg r "$(printf '%s' "$cur" | jq -r .revision)" "$3" "$2")" > /dev/null
    fi
    [ "$try" -lt 3 ] && sleep 20
  done
  hub GET "$1" | jq -S . > "$4"
}
put_back "$E" "$OUT/before-email.json" \
  '{revision:$r, enabled, server, port, tls, username:"", password:"", senderName, recipients:["","",""],
    attachment, intervalSeconds, schedule}' "$OUT/after-email.json"
check "email put back: GET equals before (revision too)" diff -q "$OUT/before-email.json" "$OUT/after-email.json"
put_back "$F" "$OUT/before-ftp.json" \
  '{revision:$r, enabled, server, port, security, transfer, anonymous, username:"", password:"", folder, stream, content,
    pictureIntervalSeconds, schedule}' "$OUT/after-ftp.json"
check "ftp put back: GET equals before (revision too)" diff -q "$OUT/before-ftp.json" "$OUT/after-ftp.json"
hub PUT /v1/hub/email "$(printf '%s' "$hreq" | jq -c '.enabled = false | .password = ""')" > /dev/null

# The hub goes; the camera is read on its own API, one request at a time.
hub DELETE "/v1/cameras/$cam" > /dev/null
cam=
for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
pids=()
sleep 2
CAM=$QA/cam.sh
"$CAM" "$HOST" "$PRIV/raw-email-after.json" GetEmailV20 1
"$CAM" "$HOST" "$PRIV/raw-ftp-after.json" GetFtpV20 1
for k in email ftp; do
  same=$(python3 -I -c 'import json,sys; a=json.load(open(sys.argv[1]))[0]; b=json.load(open(sys.argv[2]))[0]; print(a["value"]==b["value"] and a["range"]==b["range"] and a["initial"]==b["initial"])' \
    "$QA/private/${k}_before.json" "$PRIV/raw-$k-after.json")
  check "raw Get${k^}V20 equals the first read (value, range, initial)" eq "$same" True
done

sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" > "$PRIV/hub.txt"
check "no password in the hub log" lacks "$SINK_PASS" "$(cat "$PRIV/hub.txt")"
check "no hub password in the hub log" lacks "$HUB_PASS" "$(cat "$PRIV/hub.txt")"
say "hub log lines with an error: $(grep -ciE "panic|error" "$PRIV/hub.txt")"
say "$failures failure(s)"
[ "$failures" = 0 ]
