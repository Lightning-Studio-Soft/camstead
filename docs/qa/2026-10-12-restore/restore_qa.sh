#!/usr/bin/env bash
# Restore after a reinstall and camera claims (ADR 0028) on an emulator,
# from the repo root in `nix develop` (README here):
#   docs/qa/2026-10-12-restore/restore_qa.sh <emulator serial> <out dir>
#
# This machine runs the cloud locally (camstead-cloud on DynamoDB Local,
# fake mail and FCM), two fresh hubs (A and B) whose Camstead cloud is that
# one, and a test-pattern camera: ffmpeg's testsrc2 through mediamtx,
# driven by the sample external driver, which reports a serial so the
# camera can be claimed. No real home, no real camera.
#
# 1. restore_link_test: the app pairs with hub A as its owner, signs in as
#    account A, links the hub (Settings → Hub → Account) and adds the camera
#    (the hub claims it for account A). `flutter test` then uninstalls the
#    app: the reinstall.
# 2. The script checks that a rejoin token is refused away from the home
#    network (from loopback, and with another phone's key).
# 3. restore_rejoin_test: a fresh install; Welcome → Restore → sign in as A
#    → the home listed → Rejoin → the camera grid; the phone is owner.
# 4. claim_test: a fresh install pairs with hub B (account B), adds the same
#    camera → "Belongs to another home" → Ask to join. The script finds the
#    request in account A's incoming list.
set -uo pipefail
DEVICE=${1:?emulator serial}
OUT=${2:?out dir}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-12-restore/private/run
rm -rf "$PRIV"
mkdir -p "$PRIV" "$OUT"
OUT=$(cd "$OUT" && pwd)
HOST=$(ip -4 route get 1.1.1.1 | sed -nE 's/.* src ([0-9.]+).*/\1/p')
# Ports not used by the other QA scripts (doorbell, onvif) or an earlier studio project (8787).
CLOUD_PORT=8821 A_PORT=18491 A_UDP=18591 B_PORT=18492 B_UDP=18592 RTSP=18594
CLOUD=http://$HOST:$CLOUD_PORT
EMAIL_A=owner-a@e2e.camstead.test
EMAIL_B=owner-b@e2e.camstead.test
CODE=424242
pids=()
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
say() { printf '%s\n' "$*" | tee -a "$OUT/qa.txt"; }
field() { grep -o "\"$1\":\"[^\"]*\"" | head -1 | cut -d'"' -f4; }
cloud() { # method path [json] [bearer]
  curl -sS -X "$1" "$CLOUD$2" -H 'content-type: application/json' \
    ${4:+-H "Authorization: Bearer $4"} ${3:+-d "$3"} < /dev/null
}
sign_in() { # email → access token
  cloud POST /v1/auth/email/start "{\"email\":\"$1\"}" > /dev/null
  cloud POST /v1/auth/email/verify "{\"email\":\"$1\",\"code\":\"$CODE\"}" | field accessToken
}

(cd "$ROOT/hub" && cargo build -q -p camstead-hub && cargo build -q -p camstead-driver-sdk --example sample) || exit 1
(cd "$ROOT/cloud" && cargo build -q -p camstead-local --bin camstead-cloud) || exit 1
curl -s -o /dev/null http://localhost:8000 || { say "DynamoDB Local isn't running (cd cloud && make ddb-local)"; exit 1; }

# The cloud: every route, fake mail and FCM, the e2e sign-in code.
PORT=$CLOUD_PORT BIND=0.0.0.0 CAMSTEAD_DEV=1 TABLE_SUFFIX="restoreqa$$" E2E_EMAIL_CODE=$CODE \
  RUST_LOG=info "$ROOT/cloud/target/debug/camstead-cloud" > "$PRIV/cloud.log" 2>&1 &
pids+=($!)

# The camera: a test pattern.
printf 'logLevel: warn\nrtspAddress: :%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\npaths:\n  all_others:\n' "$RTSP" > "$PRIV/mediamtx.yml"
# mediamtx writes a self-signed certificate and key where it runs: private/.
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
ffmpeg -loglevel error -re -f lavfi -i testsrc2=size=896x512:rate=10 -c:v libx264 -preset ultrafast \
  -tune zerolatency -g 10 -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$RTSP/qa" > "$PRIV/ffmpeg.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 60); do curl -s -o /dev/null "http://127.0.0.1:$CLOUD_PORT/health" && break; sleep 0.5; done
curl -s -o /dev/null "http://127.0.0.1:$CLOUD_PORT/health" || { say "the cloud didn't start (private/run/cloud.log)"; exit 1; }

# Two hubs whose Camstead cloud is the local one (locked: away access on),
# with the sample driver for the test pattern (host 127.0.0.1).
hub() { # name port udp
  mkdir -p "$PRIV/hub$1"
  SAMPLE_RTSP_URL="rtsp://127.0.0.1:$RTSP/qa" RUST_LOG=info,str0m=warn \
    "$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hub$1" --port "$2" --udp-port "$3" \
    --hosted-cloud-url "$CLOUD" --cloud-url "$CLOUD" \
    --driver "$ROOT/hub/target/debug/examples/sample" run > "$PRIV/hub$1.log" 2>&1 &
  pids+=($!)
  for _ in $(seq 1 60); do curl -sk -o /dev/null "https://127.0.0.1:$2/v1/hub" && break; sleep 0.5; done
}
pair_link() { # name port
  "$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hub$1" --port "$2" \
    --hosted-cloud-url "$CLOUD" --cloud-url "$CLOUD" pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1
}
hub A $A_PORT $A_UDP
hub B $B_PORT $B_UDP
LINK_A=$(pair_link A $A_PORT)
LINK_B=$(pair_link B $B_PORT)
case "$LINK_A$LINK_B" in camstead://*camstead://*) ;; *) say "no pairing links"; exit 1 ;; esac
HUB_A=$(curl -sk "https://127.0.0.1:$A_PORT/v1/hub" | field id)
say "cloud $CLOUD, hub A $HUB_A (:$A_PORT), hub B (:$B_PORT), test pattern rtsp://127.0.0.1:$RTSP/qa"

cd "$ROOT/app" || exit 1
COMMON=(--dart-define=CLOUD_URL="$CLOUD" --dart-define=E2E_EMAIL_CODE=$CODE --dart-define=DEV_MENU=true --dart-define=DEMO_LIVE_EVENTS=false)
journey() { # test file, then defines
  local test=$1
  shift
  tool/capture_shots.sh "$DEVICE" "$OUT" "integration_test/$test" "${COMMON[@]}" "$@" 2>&1 |
    tee -a "$OUT/journey.log" | grep -E 'CAMSTEAD_(SHOT|RESULT)|Some tests failed|All tests passed' || true
  local status=${PIPESTATUS[0]}
  say "$test exit=$status"
  return "$status"
}

# 1. Pair, sign in, link, add the camera; then flutter test uninstalls the app.
journey restore_link_test.dart --dart-define=PAIR_URI="$LINK_A" --dart-define=ACCOUNT_EMAIL=$EMAIL_A \
  --dart-define=CAMERA_HOST=127.0.0.1 --dart-define=CAMERA_USER=admin --dart-define=CAMERA_PASS=test-pattern \
  --dart-define=CAMERA_NAME="Front Door" || exit 1
TOKEN_A=$(sign_in $EMAIL_A)
say "account A's homes: $(cloud GET /v1/me/homes '' "$TOKEN_A" | grep -o '"name":"[^"]*"' | tr '\n' ' ')"
say "hub A's devices after linking: $("$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hubA" devices | awk '{print $2"/"$4}' | tr '\n' ' ')"

# 2. A rejoin token away from home: refused.
DEVKEY=h66IO2N95bOqByTKKE64S9yh7j3B06kQ4dmuSyUz5vQ
REJOIN=$(cloud POST "/v1/me/homes/$HUB_A/rejoin" "{\"publicKey\":\"$DEVKEY\"}" "$TOKEN_A" | field token)
[ -n "$REJOIN" ] || say "FAILED: no rejoin token for account A"
body="{\"token\":\"$REJOIN\",\"deviceName\":\"Elsewhere\",\"platform\":\"desktop\",\"publicKey\":\"$DEVKEY\"}"
say "rejoin from loopback (not the home network): $(curl -sk -X POST "https://127.0.0.1:$A_PORT/v1/rejoin" -H 'content-type: application/json' -d "$body" < /dev/null)"
other="{\"token\":\"$REJOIN\",\"deviceName\":\"Other key\",\"platform\":\"desktop\",\"publicKey\":\"j0DFrbaPJWJK5bIU6nZ6bslNgp09e14a0bpvPiE4KF8\"}"
say "rejoin at home with another phone's key: $(curl -sk -X POST "https://$HOST:$A_PORT/v1/rejoin" -H 'content-type: application/json' -d "$other" < /dev/null)"
TOKEN_B=$(sign_in $EMAIL_B)
say "account B asking for hub A's rejoin token: $(cloud POST "/v1/me/homes/$HUB_A/rejoin" "{\"publicKey\":\"$DEVKEY\"}" "$TOKEN_B")"

# 3. The fresh install restores and rejoins at home.
journey restore_rejoin_test.dart --dart-define=ACCOUNT_EMAIL=$EMAIL_A --dart-define=CAMERA_NAME="Front Door" || exit 1
say "hub A's devices after the rejoin: $("$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hubA" devices | awk '{print $2"/"$4}' | tr '\n' ' ')"
hublog() { sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub$1.log"; }
hublog A | grep -iE 'rejoin|linked|claim' | sed -E 's/^([0-9T:-]+)\.[0-9]+Z +[A-Z]+ [^ ]+: /\1Z /' | sed 's/^/hub A: /' | tee -a "$OUT/qa.txt"

# 4. A second account's hub can't add the claimed camera; it asks to join.
journey claim_test.dart --dart-define=PAIR_URI="$LINK_B" --dart-define=ACCOUNT_EMAIL=$EMAIL_B \
  --dart-define=CAMERA_HOST=127.0.0.1 --dart-define=CAMERA_USER=admin --dart-define=CAMERA_PASS=test-pattern
status=$?
say "hub B's cameras: $(curl -sk "https://127.0.0.1:$B_PORT/v1/hub" | grep -o '"cameraCount":[0-9]*')"
say "account A's join requests: $(cloud GET /v1/me/join-requests '' "$TOKEN_A")"
say "mail to account A: $(curl -sS "http://127.0.0.1:$CLOUD_PORT/_local/home-mail?email=$EMAIL_A" < /dev/null | grep -o '"subject":"[^"]*"' | tr '\n' ' ')"
hublog B | grep -iE 'claim' | sed -E 's/^([0-9T:-]+)\.[0-9]+Z +[A-Z]+ [^ ]+: /\1Z /' | sed 's/^/hub B: /' | tee -a "$OUT/qa.txt"
exit "$status"
