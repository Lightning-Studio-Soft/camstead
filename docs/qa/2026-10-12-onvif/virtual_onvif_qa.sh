#!/usr/bin/env bash
# A camera that isn't a Reolink, through the ONVIF driver with no code of
# its own (Phase 3's "a non-Reolink camera works without code"; ADR 0020).
# The camera: a test pattern (mediamtx + ffmpeg, main 1280×720 and sub
# 640×360) with JPEG snapshots, wrapped as an ONVIF device by
# daniela-hase/onvif-server (MIT, Node.js; Profile S, no PTZ or events),
# an ONVIF stack unrelated to Reolink's. From the repo root, in `nix develop`:
#   docs/qa/2026-10-12-onvif/virtual_onvif_qa.sh <onvif-server checkout> <out dir>
# The checkout (README here): commit 7aa2c54, `npm install --ignore-scripts`.
# It runs `onvif_probe` against the device, then `onvif_qa.sh` through a
# fresh hub.
set -uo pipefail
SRV=$(cd "${1:?onvif-server checkout}" && pwd)
OUT=${2:?out dir}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-12-onvif/private/virtual
rm -rf "$PRIV"
mkdir -p "$PRIV/snap" "$OUT"
OUT=$(cd "$OUT" && pwd)
IFACE=$(ip -o -4 route get 1.1.1.1 | sed -nE 's/.* dev ([^ ]+).*/\1/p')
HOST=$(ip -o -4 route get 1.1.1.1 | sed -nE 's/.* src ([0-9.]+).*/\1/p')
# The MAC the interface has here (`ip`): /sys can show the hardware one,
# which differs in a network namespace (an isolated sandbox namespace), and the server
# then finds no interface.
MAC=$(ip -o link show "$IFACE" | sed -nE 's/.*link\/ether ([0-9a-f:]+).*/\1/p')
RTSP=8564 SNAP=8590 ONVIF=8081 PROXY_RTSP=8556 PROXY_SNAP=8591
pids=()
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done; }
trap cleanup EXIT
say() { printf '%s\n' "$*" | tee -a "$OUT/qa.txt"; }
: > "$OUT/qa.txt"

# The camera's streams and snapshots.
printf 'logLevel: warn\nrtspAddress: 127.0.0.1:%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\npaths:\n  all_others:\n' $RTSP > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
for s in main:1280x720 sub:640x360; do
  ffmpeg -loglevel error -re -f lavfi -i "testsrc2=size=${s#*:}:rate=10" -c:v libx264 -preset ultrafast \
    -tune zerolatency -g 10 -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$RTSP/${s%%:*}" > "$PRIV/ffmpeg-${s%%:*}.log" 2>&1 &
  pids+=($!)
  ffmpeg -loglevel error -f lavfi -i "testsrc2=size=${s#*:}" -frames:v 1 -q:v 4 -y "$PRIV/snap/${s%%:*}.jpg"
done
python3 -m http.server $SNAP --bind 127.0.0.1 --directory "$PRIV/snap" > "$PRIV/snap.log" 2>&1 &
pids+=($!)

# The ONVIF device in front of them (one device: this machine's interface).
cat > "$PRIV/onvif.yaml" <<EOF
onvif:
  - mac: $MAC
    ports:
      server: $ONVIF
      rtsp: $PROXY_RTSP
      snapshot: $PROXY_SNAP
    name: TestPattern
    uuid: 6f1c2d0e-2b7a-4c55-9b1e-0a5c7e3d9f42
    highQuality:
      rtsp: /main
      snapshot: /main.jpg
      width: 1280
      height: 720
      framerate: 10
      bitrate: 1024
      quality: 4
    lowQuality:
      rtsp: /sub
      snapshot: /sub.jpg
      width: 640
      height: 360
      framerate: 10
      bitrate: 256
      quality: 1
    target:
      hostname: 127.0.0.1
      ports:
        rtsp: $RTSP
        snapshot: $SNAP
EOF
(cd "$SRV" && exec nix shell nixpkgs#nodejs -c node main.js "$PRIV/onvif.yaml") > "$PRIV/onvif-server.log" 2>&1 &
pids+=($!)
# Ready once it answers a clock request (the port opens before its SOAP
# services have loaded).
clock='<?xml version="1.0" encoding="UTF-8"?><s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope"><s:Body><GetSystemDateAndTime xmlns="http://www.onvif.org/ver10/device/wsdl"/></s:Body></s:Envelope>'
for _ in $(seq 1 60); do
  curl -sf -o /dev/null -H 'content-type: application/soap+xml' --data "$clock" "http://$HOST:$ONVIF/onvif/device_service" && break
  sleep 0.5
done
say "a test-pattern camera as an ONVIF device (daniela-hase/onvif-server) at $HOST:$ONVIF"

say "== the driver alone (onvif_probe)"
(cd "$ROOT/hub" && cargo build -q -p camstead-onvif --example onvif_probe) || exit 1
CAM_PASS=test-pattern RUST_LOG=warn "$ROOT/hub/target/debug/examples/onvif_probe" "$HOST:$ONVIF" 2>&1 |
  grep -v '^\s*$' | tee -a "$OUT/qa.txt"

say "== WS-Discovery, asked at this machine (maker and model from the scopes, ADR 0051)"
"$ROOT/hub/target/debug/examples/onvif_probe" --discover "$HOST" 2>&1 | grep -v '^\s*$' | tee -a "$OUT/qa.txt"

say "== through a fresh hub (onvif_qa.sh)"
CAM_PASS=test-pattern ADDRESS_ONLY=1 PORT=18481 UDP=18581 DEV_PORT=8189 \
  "$ROOT/docs/qa/2026-10-12-onvif/onvif_qa.sh" "$HOST:$ONVIF" "$OUT/hub" 2>&1 | tee -a "$OUT/qa.txt"
