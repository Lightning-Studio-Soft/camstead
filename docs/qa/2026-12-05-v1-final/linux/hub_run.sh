#!/usr/bin/env bash
# From docs/qa/2026-11-18-hub-platforms/linux (HOST_DATA=<dir>: the container's /data
# on this machine, a disk with room for clips). The hub on Linux against a camera, the steps of
# docs/qa/2026-10-18-hub-macos-windows/hub_run.sh plus the main stream,
# ffprobe and events. Holding the camera lock, from the repository root:
#   app/tool/lock.sh camera bash -c 'set -a; . ~/.config/camstead/cam.env; set +a; exec "$0" "$@"' \
#     docs/qa/2026-11-18-hub-platforms/linux/hub_run.sh <out> <camera host> [seconds] [event wait s]
# CAM_USER and CAM_PASS come from the environment (never printed); the
# camera's login body goes to curl on stdin.
#
# Where the hub runs (environment):
#   HUB=<binary>               this machine (default hub/target/release/camstead-hub)
#   IMAGE=<image> [BIN=<path>]  a container with host networking: a stock
#                              image with the binary mounted at /opt/hub
#                              (BIN, the binary on this machine), or the
#                              hub's own image (no BIN)
# BRAND: the camera's driver (reolink; onvif for the fake ONVIF camera,
# login camstead / fake-camera-pw).
# PORT, UDP, DEV: the hub's ports (18443, 18555, 127.0.0.1:18181), away
# from the defaults other runs use.
#
# A fresh hub (--no-cloud) is paired with `camstead-hub pair` and
# POST /v1/pair, adds the Reolink, waits for it online, takes a snapshot of
# sub and main, keeps a headless Chrome viewer on the console's soak page
# for 15 s on sub, then main (frames counted by the browser), records
# <seconds> (10) of sub, downloads the clip and reads it with ffprobe,
# lists the events after <event wait> s (0), removes the camera and stops
# the hub with SIGINT. Pictures, clips and the hub's log show the camera's picture
# and LAN addresses: <out> must be a private/ folder. run.txt has the LAN
# addresses replaced.
set -u
OUT=${1:?out dir}
CAM=${2:?camera host}
SECS=${3:-10}
EVENT_WAIT=${4:-0}
ROOT=$(git rev-parse --show-toplevel)
PORT=${PORT:-18443}
UDP=${UDP:-18555}
DEV=${DEV:-127.0.0.1:18181}
API=https://127.0.0.1:$PORT
IMAGE=${IMAGE:-}
BIN=${BIN:-}
HUB=${HUB:-$ROOT/hub/target/release/camstead-hub}
CTR=camstead-hub-linux-qa-$$
BRAND=${BRAND:-reolink}
CAM_USER=${CAM_USER:-admin}
CAM_PASS=${CAM_PASS-}
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
DATA=$OUT/data
rm -rf "$DATA" "$OUT/chrome"
mkdir -p "$DATA"
: > "$OUT/run.txt"
say() { printf '%s\n' "$*" | sed -E 's/192\.168\.[0-9]+\.[0-9]+/<lan>/g' | tee -a "$OUT/run.txt"; }
fail() {
  say "FAILED: $*"
  exit 1
}
hub() { # method path [json]: as the hub's owner
  curl -ksS -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" -H 'content-type: application/json' ${3:+-d "$3"}
}
json() {
  local s=$1
  s=${s//\\/\\\\}
  s=${s//\"/\\\"}
  printf '"%s"' "$s"
}
field() { grep -o "\"$1\":\"[^\"]*\"" | head -1 | cut -d'"' -f4; }
num() { grep -o "\"$1\":[0-9]*" | head -1 | cut -d: -f2; }
flag() { grep -o "\"$1\":[a-z]*" | head -1 | cut -d: -f2; }
probe() { # file: what ffprobe reads in it
  ffprobe -v error -select_streams v:0 -count_packets \
    -show_entries stream=codec_name,width,height,nb_read_packets:format=format_name,duration \
    -of compact=p=0:nk=0 "$1" 2>&1 | tr '\n' ' '
}

# Where the hub runs.
if [ -n "$IMAGE" ]; then
  ARGS=(--data-dir /data --port "$PORT" --udp-port "$UDP" --no-cloud --dev-http "$DEV")
  if [ -n "$BIN" ]; then
    MOUNT=(-v "$(dirname "$BIN"):/opt/hub:ro" --entrypoint /opt/hub/camstead-hub)
    EXE=/opt/hub/camstead-hub
  else
    MOUNT=()
    EXE=/usr/local/bin/camstead-hub
  fi
  VOL=$CTR-data
  hub_bin() { docker run --rm "${MOUNT[@]}" "$IMAGE" "$@"; }
  hub_start() {
    docker volume create "$VOL" > /dev/null
    docker run -d --name "$CTR" --network host -v "${HOST_DATA:-$VOL}:/data" "${MOUNT[@]}" "$IMAGE" "${ARGS[@]}" run > /dev/null
  }
  hub_pair() { docker exec "$CTR" "$EXE" --data-dir /data pair; }
  hub_alive() { [ "$(docker inspect -f '{{.State.Running}}' "$CTR" 2> /dev/null)" = true ]; }
  hub_int() { docker kill -s INT "$CTR" > /dev/null; }
  hub_code() { docker inspect -f '{{.State.ExitCode}}' "$CTR"; }
  hub_log() { docker logs "$CTR" > "$OUT/hub.log" 2>&1; }
  hub_files() { docker run --rm -v "${HOST_DATA:-$VOL}:/data:ro" --entrypoint /usr/bin/stat debian:12 -c '%A %U %n' /data/hub.db /data/identity.pk8 /data/tls/key.pem 2>&1 | sed 's|/data/||g' | tr '\n' ' '; }
  hub_kill() {
    docker rm -f "$CTR" > /dev/null 2>&1
    docker volume rm "$VOL" > /dev/null 2>&1
  }
  where="container $IMAGE${BIN:+ ($(docker run --rm --entrypoint /bin/sh "$IMAGE" -c '. /etc/os-release; echo "$PRETTY_NAME, glibc $(ldd --version | head -1 | grep -o "[0-9.]*$")"'), the binary mounted)}, host network"
else
  [ -x "$HUB" ] || fail "no hub binary at $HUB"
  hubpid=""
  hub_bin() { "$HUB" "$@"; }
  hub_start() {
    "$HUB" --data-dir "$DATA" --port "$PORT" --udp-port "$UDP" --no-cloud --dev-http "$DEV" run > "$OUT/hub.log" 2>&1 &
    hubpid=$!
  }
  hub_pair() { "$HUB" --data-dir "$DATA" pair; }
  hub_alive() { kill -0 "$hubpid" 2> /dev/null; }
  hub_int() { kill -INT "$hubpid"; }
  hub_code() {
    wait "$hubpid"
    echo $?
  }
  hub_log() { :; }
  hub_files() { stat -c '%A %U %n' "$DATA/hub.db" "$DATA/identity.pk8" "$DATA/tls/key.pem" | sed "s|$DATA/||g" | tr '\n' ' '; }
  hub_kill() { [ -n "$hubpid" ] && kill "$hubpid" 2> /dev/null; }
  where="this machine"
fi

chromepid=""
cleanup() {
  [ -n "${cam:-}" ] && hub DELETE "/v1/cameras/$cam" > /dev/null 2>&1
  [ -n "$chromepid" ] && kill "$chromepid" 2> /dev/null
  hub_log
  hub_kill
}
trap cleanup EXIT

curl -sk -o /dev/null --max-time 2 "$API/v1/hub" && fail "something answers on $PORT already"
say "machine: $(. /etc/os-release && echo "$ID $VERSION_ID") $(uname -m), kernel $(uname -r); hub runs on $where"
say "hub: $(hub_bin --version 2>&1)"
say "default data dir: $(hub_bin --help 2>&1 | grep -A2 -e '--data-dir' | grep -o 'default: [^]]*')"
hub_start
up=""
for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && up=1 && break; sleep 0.5; done
[ -n "$up" ] || fail "the API never answered"
say "api: $(curl -sk "$API/v1/hub" | grep -o '"name":"[^"]*"' | head -1), lan $(curl -sk "$API/v1/hub" | grep -o '"lanAddresses":\[[^]]*\]')"

link=$(hub_pair 2> /dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
[ -n "$link" ] || fail "no pairing link"
code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(hub POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"Port check (Linux)\",\"platform\":\"desktop\"}" | field token)
[ -n "$owner" ] || fail "pairing failed"
say "paired: $(hub GET /v1/devices | grep -o '"role":"[a-z]*"' | head -1)"

# The body (with the password) on curl's stdin, never its command line.
r=$(printf '{"brand":"%s","host":"%s","username":%s,"password":%s,"name":"Port check"}' \
  "$BRAND" "$CAM" "$(json "$CAM_USER")" "$(json "$CAM_PASS")" |
  curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' -d @-)
cam=$(printf '%s' "$r" | field id)
# A refused login: stop at once (the camera locks logins after 10).
[ -n "$cam" ] || fail "no camera: $(printf '%s' "$r" | head -c 300)"
status=""
t0=$SECONDS
for _ in $(seq 1 120); do
  status=$(hub GET "/v1/cameras/$cam" | field status)
  case $status in online | auth_failed) break ;; esac
  sleep 0.5
done
say "camera: $(hub GET "/v1/cameras/$cam" | field model), status $status after $((SECONDS - t0)) s"
[ "$status" = online ] || fail "the camera isn't online ($status)"

sleep 2
for s in sub main; do
  http=$(curl -ksS -o "$OUT/snapshot-$s.jpg" -w '%{http_code} %{content_type} %{size_download}' "$API/v1/cameras/$cam/snapshot?stream=$s" -H "Authorization: Bearer $owner")
  say "snapshot $s: $http; $(ffprobe -v error -show_entries stream=codec_name,width,height -of compact=p=0 "$OUT/snapshot-$s.jpg" 2>&1 | head -1)"
done

CHROME=${CHROME:-google-chrome-stable}
for s in sub main; do
  "$CHROME" --headless=new --disable-gpu --no-first-run --user-data-dir="$OUT/chrome-$s" --autoplay-policy=no-user-gesture-required \
    "http://$DEV/?soak=$s&seconds=15" > "$OUT/chrome-$s.log" 2>&1 &
  chromepid=$!
  last=""
  for _ in $(seq 1 60); do
    hub_log
    grep -q "\"soak\":\"$s\",\"camera\":\"[^\"]*\",\"done\":true\|\"soak\":\"$s\",\"done\":true" "$OUT/hub.log" && break
    sleep 1
  done
  kill "$chromepid" 2> /dev/null
  wait "$chromepid" 2> /dev/null
  chromepid=""
  hub_log
  last=$(sed 's/\x1b\[[0-9;]*m//g' "$OUT/hub.log" | grep -oE "report=[{]\"soak\":\"$s\",(\"camera\":\"[^\"]*\",)?\"second\":[^}]*[}]" | tail -1)
  say "live $s (headless Chrome, WebRTC): ${last:-no report}"
  rm -rf "$OUT/chrome-$s"
done

sleep 2
r=$(hub POST "/v1/cameras/$cam/recording" '{"stream":"sub"}')
clip=$(printf '%s' "$r" | field id)
[ -n "$clip" ] || fail "no recording: $r"
for _ in $(seq 1 100); do
  [ "$(hub GET "/v1/cameras/$cam/recording" | flag capturing)" = true ] && break
  sleep 0.1
done
sleep "$SECS"
r=$(hub DELETE "/v1/cameras/$cam/recording/$clip")
say "recording ($SECS s of sub): durationMs $(printf '%s' "$r" | num durationMs), sizeBytes $(printf '%s' "$r" | num sizeBytes)"
http=$(curl -ksS -o "$OUT/clip.mp4" -w '%{http_code} %{content_type} %{size_download}' "$API/v1/clips/$clip" -H "Authorization: Bearer $owner")
say "clip download: $http"
say "clip ffprobe: $(probe "$OUT/clip.mp4")"

[ "$EVENT_WAIT" -gt 0 ] && sleep "$EVENT_WAIT"
ev=$(hub GET "/v1/events?cameraId=$cam&limit=200")
say "events after $((SECONDS - t0)) s online: $(printf '%s' "$ev" | grep -o '"kind":"[a-z_]*"' | sort | uniq -c | tr -s ' ' | tr '\n' ';' || true) ($(printf '%s' "$ev" | grep -o '"id":"' | wc -l) in all)"
printf '%s\n' "$ev" > "$OUT/events.json"

hub DELETE "/v1/cameras/$cam" > /dev/null
cam=""
hub_int
code=""
for _ in $(seq 1 30); do
  if ! hub_alive; then
    code=$(hub_code)
    break
  fi
  sleep 0.5
done
hub_log
say "stop (SIGINT): exit ${code:-still running}, $(grep -c 'shutting down' "$OUT/hub.log") \"shutting down\", $(grep -ciE 'panic' "$OUT/hub.log") panics, $(sed 's/\x1b\[[0-9;]*m//g' "$OUT/hub.log" | grep -c ' ERROR ') ERROR lines"
say "owner-only: $(hub_files)"
exit 0
