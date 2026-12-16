#!/usr/bin/env bash
# ONVIF v2 through a fresh hub (ADR 0051), against the driver tests' fake
# ONVIF camera (`examples/fake_onvif_camera.rs`) in front of a test pattern.
# Nothing from a real home, no real camera. From the repo root, in
# `nix develop .#rust`:
#   docs/qa/2026-10-18-onvif-v2/fake_camera_qa.sh <out dir>
# The camera: mediamtx + ffmpeg (main 1280x720, sub 640x360, H.264), and
# the fake SOAP server saying H.265 on both encoders behind Media 2 (Media
# 1 lists only the small one, as H.264), wanting HTTP
# Digest and a token signed on its own clock (an hour ahead), with eight
# preset slots, a home position and a vehicle every 30 s.
# The hub adds it as `onvif`, then: the codec switch through the API, the
# presets (list, save, rename, go to, delete), the home position, the
# camera's own vehicle event, a restart, removal. PORT/UDP/DEV_PORT/RTSP
# move it when another QA runs.
set -uo pipefail
OUT=${1:?out dir}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-18-onvif-v2/private/fake
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=${PORT:-18491} UDP=${UDP:-18591} DEV=${DEV_PORT:-8193} RTSP=${RTSP:-8574} ONVIF=${ONVIF:-18095}
API=https://127.0.0.1:$PORT
HUB=$ROOT/hub/target/debug/camstead-hub
FAKE=$ROOT/hub/target/debug/examples/fake_onvif_camera
NAME="QA fake onvif"
pids=()
hub_pid=
cleanup() {
  [ -n "$hub_pid" ] && kill "$hub_pid" 2>/dev/null
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
}
trap cleanup EXIT
: > "$OUT/qa.txt"
say() { printf '%s\n' "$*" | tee -a "$OUT/qa.txt"; }
fail() { say "FAIL: $*"; exit 1; }
call() { # method path [x: a JSON body on stdin] [curl options]: as the owner
  local method=$1 path=$2 body=()
  shift 2
  if [ "${1:-}" = x ]; then body=(--data-binary @-); shift; fi
  curl -ksS -X "$method" "$API$path" -H "Authorization: Bearer ${owner:-}" -H 'content-type: application/json' \
    "${body[@]}" "$@"
}
field() { grep -o "\"$1\":\"[^\"]*\"" | head -1 | cut -d'"' -f4; }
plain() { sed 's/\x1b\[[0-9;]*m//g' "${1:-$PRIV/hub.log}"; }
log_has() { plain | grep -q "$1"; }
wait_log() { # pattern seconds
  for _ in $(seq 1 "$2"); do log_has "$1" && return 0; sleep 1; done
  return 1
}
start_hub() {
  RUST_LOG=info,str0m=warn,camstead_onvif=debug "$HUB" --data-dir "$PRIV/hub" --port $PORT --udp-port $UDP \
    --no-cloud --dev-http 127.0.0.1:$DEV run >> "$PRIV/hub.log" 2>&1 &
  hub_pid=$!
  for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && return 0; sleep 0.5; done
  fail "the hub didn't start"
}

(cd "$ROOT/hub" && cargo build -q -p camstead-hub && cargo build -q -p camstead-onvif --example fake_onvif_camera) || exit 1

# The test pattern.
printf 'logLevel: warn\nrtspAddress: 127.0.0.1:%s\nrtpAddress: :18968\nrtcpAddress: :18969\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\npaths:\n  all_others:\n' "$RTSP" > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
for s in main:1280x720 sub:640x360; do
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=${s#*:}:rate=10" -c:v libx264 -preset ultrafast \
    -tune zerolatency -g 10 -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$RTSP/${s%%:*}" > "$PRIV/ffmpeg-${s%%:*}.log" 2>&1 &
  pids+=($!)
done
# The fake ONVIF camera in front of it.
"$FAKE" "127.0.0.1:$ONVIF" --h265 --digest --rtsp "rtsp://127.0.0.1:$RTSP" --events 30 > "$PRIV/fake.log" 2>&1 &
pids+=($!)
for _ in $(seq 1 40); do grep -q listening "$PRIV/fake.log" && break; sleep 0.25; done
CAM=127.0.0.1:$ONVIF
say "a test pattern behind the fake ONVIF camera at $CAM (H.265 on Media 2, Digest, its clock an hour ahead)"

start_hub
link=$("$HUB" --data-dir "$PRIV/hub" --port $PORT --no-cloud pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
owner=$(printf '{"code":"%s","deviceName":"Owner (QA)","platform":"desktop"}' "$code" | call POST /v1/pair x | field token)
[ -n "$owner" ] || fail "the owner couldn't pair"
say "1. a fresh hub (no cloud), paired as its owner"

camera=$(printf '{"brand":"onvif","host":"%s","username":"camstead","password":"fake-camera-pw","name":"%s"}' "$CAM" "$NAME" | call POST /v1/cameras x)
id=$(printf '%s' "$camera" | field id)
[ -n "$id" ] || fail "adding: $(printf '%s' "$camera" | head -c 300)"
say "2. added: model $(printf '%s' "$camera" | field model)"
say "   capabilities $(printf '%s' "$camera" | grep -o '"capabilities":{[^}]*}[^}]*}' | head -1)"
say "   streams $(printf '%s' "$camera" | grep -o '"streams":\[[^]]*\]')"
printf '%s' "$camera" | grep -q '"codecSwitch":true' || fail "no codec switch offered"
printf '%s' "$camera" | grep -q '"presets":true' || fail "no presets"
printf '%s' "$camera" | grep -q '"guard":true' || fail "no home position"
printf '%s' "$camera" | grep -q '"vehicle"' || fail "no vehicle among the detections"
wait_log "streaming source=$NAME/sub" 40 || fail "no stream"
say "3. streaming from Media 2's addresses: $(plain | grep -o "streaming source=$NAME/[a-z]*" | sort -u | tr '\n' ' ')"

codec=$(call GET "/v1/cameras/$id/codec")
say "4. GET codec: $codec"
printf '%s' "$codec" | grep -q '"canSwitch":true' || fail "can't switch"
switched=$(printf '{"codec":"h264"}' | call PUT "/v1/cameras/$id/codec" x)
say "   PUT codec h264: $switched"
printf '%s' "$switched" | grep -q '"canSwitch":false' || fail "the switch"
t=$(date +%s)
for _ in $(seq 1 30); do
  cam=$(call GET "/v1/cameras/$id")
  printf '%s' "$cam" | grep -q '"codecSwitch":true' || break
  sleep 1
done
say "   the camera read again after $(( $(date +%s) - t )) s: streams $(printf '%s' "$cam" | grep -o '"streams":\[[^]]*\]')"
printf '%s' "$cam" | grep -q '"codecSwitch":true' && fail "still offers the switch"
log_has "the camera's codec changed" || fail "the hub didn't read the camera again"
say "   hub: $(plain | grep -o "the camera's codec changed.*" | head -1)"
code=$(call GET "/v1/cameras/$id/codec" -o /dev/null -w '%{http_code}')
say "   GET codec now: HTTP $code (409: nothing to switch)"

presets=$(call GET "/v1/cameras/$id/ptz/presets")
say "5. presets: $presets"
saved=$(printf '{"name":"QA porch"}' | call POST "/v1/cameras/$id/ptz/presets" x)
pid=$(printf '%s' "$saved" | grep -o '"id":[0-9]*' | cut -d: -f2)
[ -n "$pid" ] || fail "saving a preset: $saved"
say "   saved: $saved"
renamed=$(printf '{"name":"QA gate"}' | call PATCH "/v1/cameras/$id/ptz/presets/$pid" x)
say "   renamed: $renamed"
printf '%s' "$renamed" | grep -q 'QA gate' || fail "rename"
went=$(printf '{"action":"preset","preset":%s}' "$pid" | call POST "/v1/cameras/$id/ptz" x -o /dev/null -w '%{http_code}')
gone=$(call DELETE "/v1/cameras/$id/ptz/presets/$pid" -o /dev/null -w '%{http_code}')
say "   gone to: HTTP $went, deleted: HTTP $gone"
[ "$went$gone" = 204204 ] || fail "go to or delete"
call GET "/v1/cameras/$id/ptz/presets" | grep -q 'QA gate' && fail "the preset stayed"

guard=$(call GET "/v1/cameras/$id/ptz/guard")
say "6. home position: $guard"
rev=$(printf '%s' "$guard" | field revision)
set_here=$(printf '{"revision":"%s","setHere":true}' "$rev" | call PUT "/v1/cameras/$id/ptz/guard" x -o /dev/null -w '%{http_code}')
on=$(printf '{"revision":"%s","enabled":true}' "$rev" | call PUT "/v1/cameras/$id/ptz/guard" x -o /dev/null -w '%{http_code}')
home=$(printf '{"action":"guard"}' | call POST "/v1/cameras/$id/ptz" x -o /dev/null -w '%{http_code}')
say "   set here: HTTP $set_here, return by itself: HTTP $on (400 expected), go home: HTTP $home"
[ "$set_here$on$home" = 200400204 ] || fail "home position"

wait_log "event started camera=$NAME kind=\"vehicle\"" 45 || fail "no vehicle event from the camera"
say "7. the camera's own vehicle (IsVehicle on TPSmartEvent): $(plain | grep -o "event started camera=$NAME kind=\"vehicle\"" | head -1)"
wait_log "event started camera=$NAME kind=\"motion\"" 20 && say "   and the line it crossed: motion"

kill "$hub_pid"; wait "$hub_pid" 2>/dev/null; hub_pid=
mv "$PRIV/hub.log" "$PRIV/hub.log.1"
start_hub
for _ in $(seq 1 60); do
  status=$(call GET "/v1/cameras/$id" | field status)
  [ "$status" = online ] && break
  sleep 1
done
say "8. after a restart, from what was saved: status $status, streams $(call GET "/v1/cameras/$id" | grep -o '"streams":\[[^]]*\]')"
[ "$status" = online ] || fail "not back online"
wait_log "streaming source=$NAME" 40 && say "   streaming again"

code=$(call DELETE "/v1/cameras/$id" -o /dev/null -w '%{http_code}')
say "9. removed: HTTP $code"
say "   ONVIF calls logged: $(plain "$PRIV/hub.log.1" | grep -c 'ONVIF call') before the restart, $(plain | grep -c 'ONVIF call') after"
say "PASS"
