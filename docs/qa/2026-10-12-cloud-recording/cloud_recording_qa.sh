#!/usr/bin/env bash
# Cloud recording on a real hub (ADR 0029), from the repo root in
# `nix develop .#rust` (README here):
#   docs/qa/2026-10-12-cloud-recording/cloud_recording_qa.sh <out dir> [seconds per phase]
#
# Everything runs on this machine, no real camera or home:
# - a test-pattern camera: mediamtx + two ffmpeg streams (main 1280x720,
#   sub 640x360), added to the hub as an `rtsp` camera;
# - a local S3 server (rclone serve s3) standing in for the R2 bucket;
# - the local cloud (`camstead-cloud` on DynamoDB Local) with that bucket
#   and its fake store;
# - a fresh hub whose helper is that cloud.
# The script is the hub's owner and the account's owner. It buys a plan,
# changes it, lets it lapse, and moves the cloud's clock 31 days for the
# sweep. Ports: cloud 18697, hub 18643 (UDP 18653, console 18683), S3
# 18691, RTSP 18654.
set -uo pipefail
OUT=${1:?out dir}
PHASE=${2:-150}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-12-cloud-recording/private/run
rm -rf "$PRIV"
mkdir -p "$PRIV/s3/camstead-qa" "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
CLOUD=18697 PORT=18643 UDP=18653 DEV=18683 S3=18691 RTSP=18654
API=https://127.0.0.1:$PORT
CLOUD_API=http://127.0.0.1:$CLOUD
BUCKET=$PRIV/s3/camstead-qa
pids=()
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done; }
trap cleanup EXIT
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
num() { grep -o "\"$1\":[0-9]*" | head -1 | cut -d: -f2; }
objects() { find "$BUCKET/$1" -type f -name '*.mp4.sealed' 2>/dev/null | wc -l; }
bytes() { find "$BUCKET/$1" -type f -name '*.mp4.sealed' -printf '%s\n' 2>/dev/null | awk '{s+=$1} END {print s+0}'; }
# Bytes per recorded minute under a prefix (the lengths come from the
# object names: <startMs>_<durationMs>_<kind>_<id>.mp4.sealed).
per_minute() {
  find "$BUCKET/$1" -type f -name '*.mp4.sealed' -printf '%s %f\n' 2>/dev/null |
    awk '{ split($2, p, "_"); b += $1; ms += p[2] } END { if (ms > 0) printf "%d", b * 60000 / ms; else print 0 }'
}
price() { grep -o '"priceCents":[0-9]*' | tail -1 | cut -d: -f2; }
buy() { # a tier through the fake store
  local signed
  signed="fake:$(printf '{"productId":"%s","transactionId":"qa-%s-%s","originalTransactionId":"qa-%s","appAccountToken":"%s"}' \
    "$1" "$$" "$1" "$$" "$account_id" | base64 -w0)"
  cloud POST /v1/purchases/apple "{\"signedTransaction\":\"$signed\"}" | field productId
}

(cd "$ROOT/hub" && cargo build -q -p camstead-hub) || exit 1
(cd "$ROOT/cloud" && cargo build -q -p camstead-local --bin camstead-cloud) || exit 1
(cd "$ROOT/cloud" && make -s ddb-local) > /dev/null || exit 1

# The bucket.
(nix shell nixpkgs#rclone -c rclone serve s3 --addr 127.0.0.1:$S3 --auth-key qa-key,qa-secret-0123456789 "$PRIV/s3") \
  > "$PRIV/rclone.log" 2>&1 &
pids+=($!)

# The cloud, with that bucket and the fake store.
DYNAMODB_ENDPOINT=http://localhost:8000 PORT=$CLOUD TABLE_SUFFIX=qa-$$ CAMSTEAD_DEV=1 RUST_LOG=info \
  RECORDING_S3_ENDPOINT=http://127.0.0.1:$S3 RECORDING_S3_BUCKET=camstead-qa RECORDING_S3_KEY=qa-key \
  RECORDING_S3_SECRET=qa-secret-0123456789 RECORDING_SWEEP_SECS=86400 \
  "$ROOT/cloud/target/debug/camstead-cloud" > "$PRIV/cloud.log" 2>&1 &
pids+=($!)

# The camera: a test pattern, main and sub.
printf 'logLevel: warn\nrtspAddress: :%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\npaths:\n  all_others:\n' "$RTSP" > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
publish() { # path size fps kbps gop
  ffmpeg -loglevel error -re -f lavfi -i "testsrc2=size=$2:rate=$3" -vf "noise=alls=12:allf=t" -c:v libx264 \
    -preset ultrafast -tune zerolatency -b:v "$4k" -maxrate "$4k" -bufsize "$((2 * $4))k" -g "$5" -pix_fmt yuv420p \
    -f rtsp "rtsp://127.0.0.1:$RTSP/$1" > "$PRIV/ffmpeg-$1.log" 2>&1 &
  pids+=($!)
}
publish main 1280x720 15 2000 30
publish sub 640x360 10 500 10
for _ in $(seq 1 60); do curl -s -o /dev/null "$CLOUD_API/health" && break; sleep 0.5; done

# The hub, its helper this cloud.
RUST_LOG=info,str0m=warn,camstead_hub::cloud_recording=debug "$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hub" \
  --port $PORT --udp-port $UDP --cloud-url "$CLOUD_API" --dev-http 127.0.0.1:$DEV run > "$PRIV/hub.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
link=$("$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hub" --port $PORT --cloud-url "$CLOUD_API" pair 2>/dev/null |
  grep -o 'camstead://pair?[^ ]*' | head -1)
code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(hub POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | field token)
[ -n "$owner" ] || fail "the owner couldn't pair"
hub_id=$(hub GET /v1/hub | field id)
cam=$(hub POST /v1/cameras "{\"brand\":\"rtsp\",\"host\":\"\",\"username\":\"qa\",\"password\":\"test-pattern\",\"name\":\"Porch\",\"mainUrl\":\"rtsp://127.0.0.1:$RTSP/main\",\"subUrl\":\"rtsp://127.0.0.1:$RTSP/sub\"}" | field id)
[ -n "$cam" ] || fail "no camera"
say "hub $hub_id with Porch ($cam): test pattern, main 1280x720 2 Mbps, sub 640x360 500 kbps"

# The account (email code), and the hub linked to it.
email="qa-$$@e2e.camstead.test"
curl -sS -o /dev/null -X POST "$CLOUD_API/v1/auth/email/start" -H 'content-type: application/json' -d "{\"email\":\"$email\"}"
signin=$(curl -sS -X POST "$CLOUD_API/v1/auth/email/verify" -H 'content-type: application/json' -d "{\"email\":\"$email\",\"code\":\"424242\"}")
account=$(printf '%s' "$signin" | field accessToken)
account_id=$(printf '%s' "$signin" | grep -o '"user":{"id":"[^"]*"' | cut -d'"' -f6)
[ -n "$account" ] && [ -n "$account_id" ] || fail "no account: $signin"
curl -sS -o /dev/null -X POST "$CLOUD_API/_local/hubs/owner" -H 'content-type: application/json' \
  -d "{\"hubId\":\"$hub_id\",\"accountId\":\"$account_id\"}"
say "account $account_id owns the hub"

# What the hub measured (the sub stream runs all the time; a minute of samples).
sleep 130
hub POST /v1/cloud-recording/refresh > "$OUT/01_status_off.json"
usage=$(grep -o '"usage":{[^}]*}' "$OUT/01_status_off.json" | head -1 | cut -d: -f2-)
say "hub: available $(grep -o '"available":[a-z]*' "$OUT/01_status_off.json" | cut -d: -f2), Porch off, measured $usage"

# 1. A plan: the sub stream 24/7, kept a day.
plan1="{\"name\":\"Porch\",\"usage\":$usage,\"streams\":[{\"stream\":\"sub\",\"record\":\"continuous\",\"retentionDays\":1,\"schedule\":null}]}"
cloud PUT "/v1/recording/cameras/$hub_id/$cam" "$plan1" > "$OUT/02_plan1.json"
product1=$(field product < "$OUT/02_plan1.json")
say "plan 1 (sub 24/7, kept 1 day): $(price < "$OUT/02_plan1.json")¢, waiting for payment → buying $product1: $(buy "$product1")"
hub POST /v1/cloud-recording/refresh > "$OUT/03_status_plan1.json"
grep -q '"state":"active"' "$OUT/03_status_plan1.json" || fail "the hub didn't take plan 1: $(cat "$OUT/03_status_plan1.json")"
sub1="r1/$hub_id/$cam/sub"
sleep "$PHASE"
hub POST /v1/cloud-recording/refresh > /dev/null
n1=$(objects "$sub1"); b1=$(bytes "$sub1")
[ "$n1" -gt 0 ] || fail "nothing uploaded under $sub1"
say "after ${PHASE}s: $n1 segment(s), $b1 bytes under $sub1/: $(per_minute "$sub1") bytes per recorded minute"
others=$(find "$BUCKET" -type f -name '*.sealed' | grep -vc "/$hub_id/$cam/" || true)
say "objects outside this camera's prefixes: $others"
head -c 4 "$(find "$BUCKET/$sub1" -type f -name '*.sealed' | head -1)" | grep -q CSR1 && say "the bucket holds sealed clips (CSR1), no plain MP4"

# Played back through the hub: listed, opened, an H.264 minute.
today=$(date -u +%F)
hub GET "/v1/cameras/$cam/cloud-clips?date=$today" > "$OUT/04_clips.json"
clip=$(field id < "$OUT/04_clips.json")
curl -ksS "$API/v1/cameras/$cam/cloud-clips/$clip" -H "Authorization: Bearer $owner" -o "$PRIV/clip1.mp4"
say "played back: $(ffprobe -v error -select_streams v:0 -show_entries stream=codec_name,width,height -show_entries format=duration -of csv=p=0 "$PRIV/clip1.mp4" | tr '\n' ' ')"

# 2. The plan changes: main 24/7 as well (more bytes), a bigger tier.
plan2="{\"name\":\"Porch\",\"usage\":$usage,\"streams\":[{\"stream\":\"sub\",\"record\":\"continuous\",\"retentionDays\":1,\"schedule\":null},{\"stream\":\"main\",\"record\":\"continuous\",\"retentionDays\":1,\"schedule\":null}]}"
cloud PUT "/v1/recording/cameras/$hub_id/$cam" "$plan2" > "$OUT/05_plan2.json"
product2=$(field product < "$OUT/05_plan2.json")
say "plan 2 (sub + main 24/7, kept 1 day): $(price < "$OUT/05_plan2.json")¢ (an upgrade, waiting for payment) → buying $product2: $(buy "$product2")"
hub POST /v1/cloud-recording/refresh > "$OUT/06_status_plan2.json"
main2="r1/$hub_id/$cam/main"
s_before=$(bytes "$sub1")
sleep "$PHASE"
hub POST /v1/cloud-recording/refresh > /dev/null
m2=$(bytes "$main2"); s2=$(( $(bytes "$sub1") - s_before ))
[ "$m2" -gt 0 ] || fail "nothing uploaded under $main2"
say "after ${PHASE}s more: main $(objects "$main2") segment(s) $m2 bytes, sub $s2 more bytes"
say "uploaded a recorded minute: plan 1 $(per_minute "$sub1") bytes → plan 2 $(( $(per_minute "$main2") + $(per_minute "$sub1") )) bytes"

# 3. The store says it expired: uploads stop, the hub records on its own.
curl -sS -o /dev/null -X POST "$CLOUD_API/_local/store/notify" -H 'content-type: application/json' \
  -d "{\"store\":\"apple\",\"originalTransactionId\":\"qa-$$\",\"event\":\"expire\"}"
hub POST /v1/cloud-recording/refresh > "$OUT/07_status_lapsed.json"
say "lapsed: state $(grep -o '"state":"[a-z]*"' "$OUT/07_status_lapsed.json" | head -1 | cut -d'"' -f4), deleteAt $(field deleteAt < "$OUT/07_status_lapsed.json")"
total=$(find "$BUCKET" -type f -name '*.sealed' | wc -l)
clips_before=$(hub GET /v1/clips | grep -o '"id"' | wc -l)
curl -sS -o /dev/null -X POST "http://127.0.0.1:$DEV/dev/cameras/$cam/simulate/person?seconds=3"
sleep 75
hub POST /v1/cloud-recording/refresh > /dev/null
clips_after=$(hub GET /v1/clips | grep -o '"id"' | wc -l)
say "75 s after the lapse: $(find "$BUCKET" -type f -name '*.sealed' | wc -l) objects (was $total); the hub's own clips $clips_before → $clips_after"
code=$(curl -ksS -o "$PRIV/clip1-after.mp4" -w '%{http_code}' "$API/v1/cameras/$cam/cloud-clips/$clip" -H "Authorization: Bearer $owner")
cmp -s "$PRIV/clip1.mp4" "$PRIV/clip1-after.mp4" && say "the first cloud clip still downloads ($code, same bytes)" || say "FAILED: the cloud clip after the lapse ($code)"

# 4. Thirty-one days later: the sweep deletes the camera's clips.
curl -sS -o /dev/null -X POST "$CLOUD_API/_local/clock" -H 'content-type: application/json' -d '{"addSeconds":2678400}'
sweep=$(curl -sS -X POST "$CLOUD_API/_local/recording/sweep")
curl -sS -o /dev/null -X DELETE "$CLOUD_API/_local/clock"
say "sweep: $sweep; left in the bucket: $(find "$BUCKET" -type f -name '*.sealed' | wc -l)"
exit 0
