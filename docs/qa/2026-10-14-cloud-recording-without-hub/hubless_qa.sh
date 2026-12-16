#!/usr/bin/env bash
# Cloud recording without a hub (ADR 0034), end to end with a real camera,
# from the repo root in `nix develop .#rust` (README here):
#   docs/qa/2026-10-14-cloud-recording-without-hub/hubless_qa.sh <out dir> [camera host] [seconds]
#
# - Here: the local cloud (camstead-cloud on DynamoDB Local, its fake
#   store, FTPS logins), a local S3 server (rclone) for the bucket, and a
#   hub run as the hub inside the app (`--this-phone`: home only, linked to
#   the account).
# - On the Mac (MAC=user@mac-host, required, on the camera's LAN): the
#   FTPS ingest (`camstead-ftps`, cloud mode), as the camera must reach it.
#   An SSH reverse tunnel takes its calls to the cloud and the bucket back
#   here (this machine takes no inbound connections).
# - The camera: a Reolink that can upload itself (CAM_USER, default admin,
#   and CAM_PASS; its factory login: admin with an empty
#   CAM_PASS). Its FTP settings are saved first and put back exactly at the
#   end. Its video is kept in `private/` and deleted after.
#
# The script is the account and the hub's owner: links the hub with a
# ticket, buys a sub 24/7 plan, checks the camera was set and uploads, ends
# the plan after <seconds> (90), checks the clip landed, plays it through
# the hub, and that the camera was cleared.
#
# ENCRYPT=1 (ADR 0035): a test key (X25519, made here, kept in private/) is
# set as the account's clip key first; the ingest must store only sealed
# clips (CSA1), the hub must answer needs_key until it's given the key, then
# play the same video. The seed must be in no log.
# Ports here: cloud 18897, S3 18891, hub 18843 (UDP 18853, console 18883);
# on the Mac: FTPS 18821, passive 18830-18849.
set -uo pipefail
OUT=${1:?out dir}
CAM_HOST=${2:?pass the camera address}
SECS=${3:-90}
MAC=${MAC:?set MAC=user@mac-host}
MAC_IP=${MAC#*@}
CAM_PASS=${CAM_PASS-}
CAM_USER=${CAM_USER:-admin}
ENCRYPT=${ENCRYPT:-0}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-14-cloud-recording-without-hub/private/run
rm -rf "$PRIV"
mkdir -p "$PRIV/s3/camstead-qa" "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
CLOUD=18897 S3=18891 PORT=18843 UDP=18853 DEV=18883 FTP=18821
API=https://127.0.0.1:$PORT
CLOUD_API=http://127.0.0.1:$CLOUD
BUCKET=$PRIV/s3/camstead-qa
MAC_DIR=camstead-hubless-qa
TOKEN=$(head -c 36 /dev/urandom | base64 -w0 | tr -d '/+=')
pids=()
: > "$OUT/qa.txt"
say() { printf '%s\n' "$*" | tee -a "$OUT/qa.txt"; }
fail() { say "FAILED: $*"; exit 1; }
hub() { # method path [json]: as the hub's owner
  curl -ksS -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" -H 'content-type: application/json' ${3:+-d "$3"}
}
cloud() { # method path [json]: as the account
  curl -sS -X "$1" "$CLOUD_API$2" -H "Authorization: Bearer ${account:-}" -H 'content-type: application/json' ${3:+-d "$3"}
}
field() { grep -o "\"$1\":\"[^\"]*\"" | head -1 | cut -d'"' -f4; }
b64url() { base64 -w0 | tr '+/' '-_' | tr -d =; }
probe() { ffprobe -v error -select_streams v:0 -show_entries stream=codec_name,width,height -show_entries format=duration -of csv=p=0 "$1" | tr '\n' ' '; }
buy() { # a tier through the fake store
  local signed
  signed="fake:$(printf '{"productId":"%s","transactionId":"qa-%s-%s","originalTransactionId":"qa-%s","appAccountToken":"%s"}' \
    "$1" "$$" "$1" "$$" "$account_id" | base64 -w0)"
  cloud POST /v1/purchases/apple "{\"signedTransaction\":\"$signed\"}" | field productId
}
cam() { # Cmd [param json]: one request to the camera's own API, its own login
  local tok reply param=${2:-}
  [ -n "$param" ] || param='{"channel":0}'
  tok=$(curl -sk -m 10 -X POST "https://$CAM_HOST/api.cgi?cmd=Login" \
    -d "[{\"cmd\":\"Login\",\"param\":{\"User\":{\"Version\":\"0\",\"userName\":\"$CAM_USER\",\"password\":\"$CAM_PASS\"}}}]" |
    grep -o '"name" *: *"[^"]*"' | head -1 | sed 's/.*"\([^"]*\)"$/\1/')
  reply=$(curl -sk -m 30 -X POST "https://$CAM_HOST/api.cgi?cmd=$1&token=$tok" -d "[{\"cmd\":\"$1\",\"action\":0,\"param\":$param}]")
  curl -sk -m 10 -X POST "https://$CAM_HOST/api.cgi?cmd=Logout&token=$tok" -d '[{"cmd":"Logout","param":{}}]' > /dev/null
  printf '%s' "$reply"
}
ftp_value() { cam GetFtpV20 | tr -d '\n' | sed 's/^\[ *{.*"value" *: *{ *"Ftp" *: *//; s/} *} *\] *$//'; }
week_on() { grep -o "\"$1\" *: *\"[01]*\"" | head -1 | grep -o '"[01]*"$' | tr -cd 1 | wc -c; }
restored=0
restore_camera() {
  [ "$restored" = 1 ] && return
  [ -s "$PRIV/ftp_before.json" ] || return
  cam SetFtpV20 "{\"Ftp\":$(cat "$PRIV/ftp_before.json")}" > "$PRIV/ftp_restore_reply.json"
  ftp_value > "$PRIV/ftp_after_restore.json"
  restored=1
}
cleanup() {
  restore_camera
  # The ingest's log first (it never holds a password or the token).
  ssh -o BatchMode=yes "$MAC" "sed 's/\x1b\[[0-9;]*m//g' ~/$MAC_DIR/run/ingest.log" > "$PRIV/ingest.log" 2>/dev/null
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
  ssh -o BatchMode=yes "$MAC" "pkill -f '$MAC_DIR/target/debug/camstead-ftps' ; rm -rf ~/$MAC_DIR/run" 2>/dev/null
  # Nothing of the camera's video stays.
  find "$PRIV" \( -name '*.mp4' -o -name '*.mp4.sealed' \) -delete 2>/dev/null
}
trap cleanup EXIT

(cd "$ROOT/hub" && cargo build -q -p camstead-hub) || exit 1
(cd "$ROOT/cloud" && cargo build -q -p camstead-local --bin camstead-cloud) || exit 1
(cd "$ROOT/cloud" && make -s ddb-local) > /dev/null || exit 1

# The camera before anything: saved, to be put back exactly.
ftp_value > "$PRIV/ftp_before.json"
grep -q '"server"' "$PRIV/ftp_before.json" || fail "the camera's FTP settings didn't read: $(head -c 300 "$PRIV/ftp_before.json")"
say "camera $CAM_HOST: FTP saved (continuous $(week_on TIMING < "$PRIV/ftp_before.json")/168 h, motion $(week_on MD < "$PRIV/ftp_before.json")/168 h)"

# The ingest on the Mac, built from this tree.
git -C "$ROOT" archive HEAD hub | ssh -o BatchMode=yes "$MAC" "mkdir -p ~/$MAC_DIR/src && rm -rf ~/$MAC_DIR/src/hub && tar -x -C ~/$MAC_DIR/src" || fail "no source on the Mac"
ssh -o BatchMode=yes "$MAC" "export PATH=\$HOME/.cargo/bin:\$PATH; cd ~/$MAC_DIR/src/hub && CARGO_TARGET_DIR=~/$MAC_DIR/target cargo build -q -p camstead-ftps --bin camstead-ftps" ||
  fail "the ingest didn't build on the Mac"
ssh -o BatchMode=yes "$MAC" "mkdir -p ~/$MAC_DIR/run && cd ~/$MAC_DIR/run && umask 077 && printf '%s' '$TOKEN' > token &&
  openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj /CN=$MAC_IP -addext subjectAltName=IP:$MAC_IP -keyout key.pem -out cert.pem 2> /dev/null" || fail "no cert on the Mac"

# The bucket and the cloud, here.
(nix shell nixpkgs#rclone -c rclone serve s3 --addr 127.0.0.1:$S3 --auth-key qa-key,qa-secret-0123456789 "$PRIV/s3") \
  > "$PRIV/rclone.log" 2>&1 &
pids+=($!)
DYNAMODB_ENDPOINT=http://localhost:8000 PORT=$CLOUD TABLE_SUFFIX=qa-$$ CAMSTEAD_DEV=1 RUST_LOG=info \
  RECORDING_S3_ENDPOINT=http://127.0.0.1:$S3 RECORDING_S3_BUCKET=camstead-qa RECORDING_S3_KEY=qa-key \
  RECORDING_S3_SECRET=qa-secret-0123456789 RECORDING_SWEEP_SECS=86400 \
  FTPS_HOST=$MAC_IP FTPS_PORT=$FTP FTPS_SERVER_TOKEN=$TOKEN \
  "$ROOT/cloud/target/debug/camstead-cloud" > "$PRIV/cloud.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 60); do curl -s -o /dev/null "$CLOUD_API/health" && break; sleep 0.5; done

# The tunnel: the Mac's 127.0.0.1:<cloud> and :<s3> are this machine's.
ssh -o BatchMode=yes -o ExitOnForwardFailure=yes -N -R 127.0.0.1:$CLOUD:127.0.0.1:$CLOUD -R 127.0.0.1:$S3:127.0.0.1:$S3 "$MAC" \
  > "$PRIV/tunnel.log" 2>&1 &
pids+=($!)
sleep 3
ssh -o BatchMode=yes "$MAC" "cd ~/$MAC_DIR/run && FTPS_BIND=0.0.0.0:$FTP FTPS_CERT=cert.pem FTPS_KEY=key.pem FTPS_PASSIVE_IP=$MAC_IP \
  FTPS_PASSIVE_PORTS=18830-18849 CLOUD_URL=http://127.0.0.1:$CLOUD FTPS_SERVER_TOKEN_FILE=token RUST_LOG=info \
  nohup ~/$MAC_DIR/target/debug/camstead-ftps > ingest.log 2>&1 &" || fail "the ingest didn't start"
for _ in $(seq 1 20); do
  ssh -o BatchMode=yes "$MAC" "grep -q 'ingest listening' ~/$MAC_DIR/run/ingest.log" && break
  sleep 1
done
ssh -o BatchMode=yes "$MAC" "grep -q 'ingest listening' ~/$MAC_DIR/run/ingest.log" ||
  fail "the ingest isn't listening: $(ssh -o BatchMode=yes "$MAC" "tail -3 ~/$MAC_DIR/run/ingest.log")"
say "ingest on $MAC_IP:$FTP (explicit TLS, passive 18830-18849), checking logins with this cloud through the tunnel"

# The hub inside the app, as Phone only runs it.
RUST_LOG=info,str0m=warn,camstead_hub::cloud_recording=debug "$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hub" \
  --port $PORT --udp-port $UDP --this-phone --hosted-cloud-url "$CLOUD_API" --dev-http 127.0.0.1:$DEV run > "$PRIV/hub.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
link=$("$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hub" --port $PORT pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(hub POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"This phone (QA)\",\"platform\":\"android\"}" | field token)
[ -n "$owner" ] || fail "the owner couldn't pair"
hub_id=$(hub GET /v1/hub | field id)
cam_id=$(hub POST /v1/cameras "{\"host\":\"$CAM_HOST\",\"username\":\"$CAM_USER\",\"password\":\"$CAM_PASS\",\"name\":\"QA camera\"}" | field id)
[ -n "$cam_id" ] || fail "no camera"
for _ in $(seq 1 60); do [ "$(hub GET "/v1/cameras/$cam_id" | field status)" = online ] && break; sleep 1; done
hub GET "/v1/cameras/$cam_id" > "$OUT/01_camera.json"
grep -q '"selfUpload":true' "$OUT/01_camera.json" || fail "the camera can't upload itself: $(grep -o '"capabilities":{[^}]*}' "$OUT/01_camera.json")"
say "hub $hub_id (this phone), camera $cam_id online, capabilities.selfUpload true"

# The account, and the hub linked to it with a ticket (as the app does).
email="qa-$$@e2e.camstead.test"
curl -sS -o /dev/null -X POST "$CLOUD_API/v1/auth/email/start" -H 'content-type: application/json' -d "{\"email\":\"$email\"}"
signin=$(curl -sS -X POST "$CLOUD_API/v1/auth/email/verify" -H 'content-type: application/json' -d "{\"email\":\"$email\",\"code\":\"424242\"}")
account=$(printf '%s' "$signin" | field accessToken)
account_id=$(printf '%s' "$signin" | grep -o '"user":{"id":"[^"]*"' | cut -d'"' -f6)
[ -n "$account" ] && [ -n "$account_id" ] || fail "no account: $signin"
ticket=$(cloud POST /v1/homes/link-tickets | field ticket)
hub PUT /v1/hub/account "{\"ticket\":\"$ticket\"}" > "$OUT/02_link.json"
grep -q '"linked":true' "$OUT/02_link.json" || fail "the hub didn't link: $(cat "$OUT/02_link.json")"
say "account $account_id; the hub linked to it with a ticket"

# ENCRYPT=1: the account's clip key, a test key made here (the app makes its
# own on the phone). Only its public half goes to the cloud.
EXT=.mp4
if [ "$ENCRYPT" = 1 ]; then
  EXT=.mp4.sealed
  openssl genpkey -algorithm X25519 -outform DER -out "$PRIV/clip_key.der" 2> /dev/null || fail "no X25519 key"
  seed=$(tail -c 32 "$PRIV/clip_key.der" | b64url)
  pub=$(openssl pkey -inform DER -in "$PRIV/clip_key.der" -pubout -outform DER | tail -c 32 | b64url)
  want_id=$(openssl pkey -inform DER -in "$PRIV/clip_key.der" -pubout -outform DER | tail -c 32 | openssl dgst -sha256 -binary | head -c 16 | b64url)
  cloud PUT /v1/recording/clip-key "{\"publicKey\":\"$pub\"}" > "$OUT/02b_clip_key.json"
  key_id=$(field keyId < "$OUT/02b_clip_key.json")
  [ "$key_id" = "$want_id" ] || fail "the clip key's id: $(cat "$OUT/02b_clip_key.json")"
  say "encrypted with your key: the account's clip key is $key_id (its public half only)"
fi

# A plan: the sub stream 24/7, kept a day; bought.
hub POST /v1/cloud-recording/refresh > "$OUT/03_status_off.json"
usage=$(grep -o '"usage":{[^}]*}' "$OUT/03_status_off.json" | head -1 | cut -d: -f2-)
[ -n "$usage" ] || usage='{"mainBps":3000000,"subBps":512000,"eventsPerDay":50,"eventSecondsPerDay":1250,"awayPermille":500,"estimated":[]}'
plan="{\"name\":\"QA camera\",\"usage\":$usage,\"streams\":[{\"stream\":\"sub\",\"record\":\"continuous\",\"retentionDays\":1,\"schedule\":null}]}"
cloud PUT "/v1/recording/cameras/$hub_id/$cam_id" "$plan" > "$OUT/04_plan.json"
product=$(field product < "$OUT/04_plan.json")
say "plan: sub 24/7, kept 1 day → buying $product: $(buy "$product")"
hub POST /v1/cloud-recording/refresh > /dev/null
for _ in $(seq 1 60); do
  hub GET /v1/cloud-recording > "$OUT/05_status_plan.json"
  grep -q '"selfUpload":true' "$OUT/05_status_plan.json" && break
  sleep 1
done
grep -q '"selfUpload":true' "$OUT/05_status_plan.json" || fail "the camera wasn't set: $(grep -o '"lastError":[^,}]*' "$OUT/05_status_plan.json")"
say "the hub set the camera to upload itself (selfUpload true, its test file sent)"

# The camera, as the hub left it.
ftp_value > "$PRIV/ftp_set.json"
say "camera FTP now: enable $(grep -o '"enable" *: *[0-9]' "$PRIV/ftp_set.json" | head -1 | grep -o '[0-9]$'), server $(grep -o '"server" *: *"[^"]*"' "$PRIV/ftp_set.json" | grep -o '"[^"]*"$'), port $(grep -o '"port" *: *[0-9]*' "$PRIV/ftp_set.json" | grep -o '[0-9]*$'), mode $(grep -o '"mode" *: *[0-9]' "$PRIV/ftp_set.json" | grep -o '[0-9]$'), stream $(grep -o '"streamType" *: *[0-9]' "$PRIV/ftp_set.json" | grep -o '[0-9]$'), continuous $(week_on TIMING < "$PRIV/ftp_set.json")/168 h, events $(week_on MD < "$PRIV/ftp_set.json")/168 h"

# Recording. Then the plan ends: the camera closes its file and is cleared.
sleep "$SECS"
cloud DELETE "/v1/recording/cameras/$hub_id/$cam_id" > "$OUT/06_ended.json"
hub POST /v1/cloud-recording/refresh > /dev/null
for _ in $(seq 1 60); do
  ftp_value > "$PRIV/ftp_cleared.json"
  grep -q '"enable" *: *0' "$PRIV/ftp_cleared.json" && break
  sleep 2
done
say "plan ended: camera FTP enable $(grep -o '"enable" *: *[0-9]' "$PRIV/ftp_cleared.json" | head -1 | grep -o '[0-9]$'), continuous $(week_on TIMING < "$PRIV/ftp_cleared.json")/168 h"

# What reached the bucket: clips under the plan's prefix only (sealed with
# ENCRYPT=1, plain MP4s otherwise).
prefix="r1/$hub_id/$cam_id/sub"
for _ in $(seq 1 60); do
  [ "$(find "$BUCKET/$prefix" -type f -name "*$EXT" 2>/dev/null | wc -l)" -gt 0 ] && break
  sleep 2
done
find "$BUCKET" -type f -printf '%P %s\n' | sed "s|$hub_id|<hub>|; s|$cam_id|<camera>|" > "$OUT/07_bucket.txt"
n=$(find "$BUCKET/$prefix" -type f -name "*$EXT" | wc -l)
[ "$n" -gt 0 ] || fail "nothing under $prefix ($(cat "$OUT/07_bucket.txt"))"
say "bucket: $n clip(s) under r1/<hub>/<camera>/sub/, $(grep -vc "/sub/" "$OUT/07_bucket.txt" || true) object(s) elsewhere"
first=$(find "$BUCKET/$prefix" -type f -name "*$EXT" | sort | head -1)
name=$(basename "$first")
short=$(printf '%s' "$name" | sed 's/_[0-9a-f-]*\.mp4/_<id>.mp4/')
if [ "$ENCRYPT" = 1 ]; then
  plain=$(find "$BUCKET" -type f -name '*.mp4' | wc -l)
  [ "$plain" = 0 ] || fail "$plain plain clip(s) in the bucket"
  [ "$(head -c 4 "$first")" = CSA1 ] || fail "$name isn't CSA1: $(head -c 16 "$first" | od -c | head -2)"
  sealed_to=$(head -c 24 "$first" | tail -c 16 | b64url)
  [ "$sealed_to" = "$key_id" ] || fail "$name is sealed to $sealed_to, not $key_id"
  ffprobe -v error "$first" > /dev/null 2>&1 && fail "$name plays as it is"
  say "first: $short ($(stat -c%s "$first") bytes): CSA1, sealed to $key_id; no plain clip anywhere; ffprobe can't read it"
else
  say "first: $short ($(stat -c%s "$first") bytes): $(probe "$first")"
fi

# Played back through the hub (its read credentials; with ENCRYPT=1, once
# the app has given it the key).
today=$(date -u +%F)
hub GET "/v1/cameras/$cam_id/cloud-clips?date=$today" > "$OUT/08_clips.json"
clip=$(field id < "$OUT/08_clips.json")
[ -n "$clip" ] || fail "the hub lists no clip: $(head -c 300 "$OUT/08_clips.json")"
if [ "$ENCRYPT" = 1 ]; then
  status=$(curl -ksS -o "$OUT/08b_needs_key.json" -w '%{http_code}' "$API/v1/cameras/$cam_id/cloud-clips/$clip" -H "Authorization: Bearer $owner")
  [ "$status" = 409 ] && grep -q '"needs_key"' "$OUT/08b_needs_key.json" && grep -q "\"keyId\":\"$key_id\"" "$OUT/08b_needs_key.json" ||
    fail "without the key: $status $(cat "$OUT/08b_needs_key.json")"
  say "without the key the hub answers 409 needs_key, keyId $key_id"
  status=$(curl -ksS -o /dev/null -w '%{http_code}' -X PUT "$API/v1/cloud-recording/keys" -H "Authorization: Bearer $owner" \
    -H 'content-type: application/json' -d "{\"keys\":[{\"keyId\":\"$key_id\",\"seed\":\"$seed\"}]}")
  [ "$status" = 204 ] || fail "the hub didn't take the key: $status"
  say "the key given to the hub (memory only): 204"
fi
curl -ksS "$API/v1/cameras/$cam_id/cloud-clips/$clip" -H "Authorization: Bearer $owner" -o "$PRIV/played.mp4"
say "through the hub: clip $clip, $(stat -c%s "$PRIV/played.mp4") bytes, $(probe "$PRIV/played.mp4")"

# The ingest's side (no passwords in it).
ssh -o BatchMode=yes "$MAC" "sed 's/\x1b\[[0-9;]*m//g' ~/$MAC_DIR/run/ingest.log" | grep -iE "listening|login|stor|kept|refused|warn|error" |
  sed "s|$hub_id|<hub>|g; s|$cam_id|<camera>|g" | tail -20 > "$OUT/09_ingest.log"
grep -q "$TOKEN" "$OUT/09_ingest.log" && fail "the token is in the ingest's log"
if [ "$ENCRYPT" = 1 ]; then
  ssh -o BatchMode=yes "$MAC" "cat ~/$MAC_DIR/run/ingest.log" > "$PRIV/ingest_full.log" 2> /dev/null
  for l in "$PRIV/ingest_full.log" "$PRIV/hub.log" "$PRIV/cloud.log"; do
    grep -qF "$seed" "$l" && fail "the key's seed is in $(basename "$l")"
  done
  say "the seed is in none of the logs (ingest, hub, cloud)"
fi

# The camera back as it was, field by field.
restore_camera
if diff <(tr -d ' \n' < "$PRIV/ftp_before.json") <(tr -d ' \n' < "$PRIV/ftp_after_restore.json") > /dev/null; then
  say "camera FTP settings restored: identical to before"
else
  say "camera FTP settings after restore differ (credentials read back masked): $(diff <(tr ',' '\n' < "$PRIV/ftp_before.json") <(tr ',' '\n' < "$PRIV/ftp_after_restore.json") | grep '^[<>]' | head -6 | tr '\n' ' ')"
fi
say "done"
exit 0
