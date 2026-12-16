#!/usr/bin/env bash
# RTSPS (RTSP over TLS, ADR 0055): test patterns served over TLS by
# mediamtx with a throwaway self-signed certificate, added to a fresh hub.
# From the repo root, in `nix develop .#rust` (README here), one step at a
# time:
#
#   rtsps_qa.sh camera start|stop|new-cert|password <pw>
#       mediamtx in private/camera: RTSPS on :18931 (TLS only for readers,
#       digest login qa-rtsps / Tls-Pattern-1), plain RTSP on :18930 for the
#       test patterns publishing to it. Paths: stream0 (H.264 1280x720 +
#       AAC, Wyze's), stream1 (H.264 640x360), h265 (H.265 1280x720),
#       AbCdEf123 (a UniFi-style token path, no login). `new-cert` makes a
#       new certificate and restarts mediamtx (a reset camera); `password`
#       changes the login (mediamtx reloads its file).
#   rtsps_qa.sh hub <out>
#       a fresh hub: the Wyze preset (RTSPS first) and a pasted rtsps://
#       link with POST /v1/cameras, a headless WebRTC viewer's frames from
#       each stream, a manual recording checked with ffprobe, the UniFi
#       link, the certificate pinned against openssl's fingerprint, a new
#       certificate refused and accepted, a wrong password held.
#
# Test patterns only: never the test camera, never a siren. The hub runs
# with CAMSTEAD_BRAND_SCAN=off (no probes to the home network). Nothing but
# this script and the README is committed: the camera, its keys and the
# hub's data live in private/ (gitignored) or <out>.
set -uo pipefail
ROOT=$(git rev-parse --show-toplevel)
QA=$ROOT/docs/qa/2026-10-19-rtsps
CAM=$QA/private/camera
RTSP=${RTSP:-18930}
RTSPS=${RTSPS:-18931}
USER_=qa-rtsps
PASS_=Tls-Pattern-1

cert() { # a new throwaway self-signed certificate for the camera
  openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=camstead-qa-rtsps" \
    -addext "subjectAltName=IP:127.0.0.1,DNS:localhost" \
    -keyout "$CAM/server.key" -out "$CAM/server.crt" 2> /dev/null
  chmod 600 "$CAM/server.key"
}

fingerprint() { # the camera's certificate, as the hub writes it (SHA-256 of the DER, hex)
  openssl x509 -in "$CAM/server.crt" -outform der | sha256sum | cut -d' ' -f1
}

config() { # password
  {
    printf 'logLevel: debug\nrtsp: yes\nrtspTransports: [tcp]\nrtspEncryption: "optional"\n'
    printf 'rtspAddress: :%s\nrtspsAddress: :%s\nrtpAddress: :18932\nrtcpAddress: :18933\n' "$RTSP" "$RTSPS"
    printf 'serverKey: server.key\nserverCert: server.crt\n'
    printf 'rtmp: no\nhls: no\nwebrtc: no\nsrt: no\napi: no\nmoq: no\n'
    printf 'rtspAuthMethods: [digest]\nauthMethod: internal\nauthInternalUsers:\n'
    printf '  - user: any\n    ips: ["127.0.0.1/32"]\n    permissions:\n      - action: publish\n'
    printf '      - action: read\n        path: AbCdEf123\n'
    printf '  - user: relay\n    pass: relay-only\n    ips: ["127.0.0.1/32"]\n    permissions:\n      - action: read\n'
    printf '  - user: %s\n    pass: %s\n    permissions:\n      - action: read\n' "$USER_" "$1"
    printf 'paths:\n  stream0:\n  stream1:\n  h265:\n  AbCdEf123:\n    source: rtsp://relay:relay-only@127.0.0.1:%s/stream1\n    sourceOnDemand: yes\n' "$RTSP"
  } > "$CAM/mediamtx.yml"
}

mediamtx_start() {
  (cd "$CAM" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) >> "$CAM/mediamtx.log" 2>&1 &
  echo $! > "$CAM/mediamtx.pid"
  for _ in $(seq 1 40); do
    (exec 3<> "/dev/tcp/127.0.0.1/$RTSPS") 2> /dev/null && return
    sleep 0.25
  done
  echo "mediamtx didn't start" >&2
}

mediamtx_stop() {
  [ -f "$CAM/mediamtx.pid" ] || return 0
  pkill -P "$(cat "$CAM/mediamtx.pid")" 2> /dev/null
  kill "$(cat "$CAM/mediamtx.pid")" 2> /dev/null
  rm -f "$CAM/mediamtx.pid"
  # Until its port is free (the next start checks that port).
  for _ in $(seq 1 40); do
    (exec 3<> "/dev/tcp/127.0.0.1/$RTSPS") 2> /dev/null || break
    sleep 0.25
  done
}

publishers_stop() {
  if [ -f "$CAM/ffmpeg.pids" ]; then
    xargs -r kill < "$CAM/ffmpeg.pids" 2> /dev/null
    rm -f "$CAM/ffmpeg.pids"
  fi
}

camera_restart() { # mediamtx again (a new certificate, a reboot), and its test patterns
  publishers_stop
  mediamtx_stop
  mediamtx_start
  publishers_start
}

camera_start() {
  mkdir -p "$CAM"
  cert
  config "$PASS_"
  : > "$CAM/mediamtx.log"
  mediamtx_start
  publishers_start
  sleep 4
  echo "certificate: $(fingerprint)"
  for p in stream0 stream1 h265; do
    printf '%s over RTSPS (ffprobe, checked against the certificate): ' "$p"
    ffprobe -v error -ca_file "$CAM/server.crt" -rtsp_transport tcp -show_entries stream=codec_name,width,height -of csv=p=0 \
      "rtsps://$USER_:$PASS_@127.0.0.1:$RTSPS/$p" | tr '\n' ' '
    echo
  done
}

publishers_start() { # the test patterns, publishing over plain RTSP on loopback
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=1280x720:rate=15" \
    -f lavfi -i "sine=frequency=880:sample_rate=16000" -c:v libx264 -preset ultrafast -tune zerolatency \
    -b:v 1500k -g 30 -keyint_min 30 -sc_threshold 0 -pix_fmt yuv420p -c:a aac -b:a 32k \
    -f rtsp -rtsp_transport tcp "rtsp://127.0.0.1:$RTSP/stream0" > "$CAM/ffmpeg-stream0.log" 2>&1 &
  echo $! > "$CAM/ffmpeg.pids"
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=640x360:rate=10" -c:v libx264 \
    -preset ultrafast -tune zerolatency -b:v 400k -g 10 -keyint_min 10 -sc_threshold 0 -pix_fmt yuv420p \
    -f rtsp -rtsp_transport tcp "rtsp://127.0.0.1:$RTSP/stream1" > "$CAM/ffmpeg-stream1.log" 2>&1 &
  echo $! >> "$CAM/ffmpeg.pids"
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=1280x720:rate=15" \
    -c:v libx265 -preset ultrafast -tune zerolatency -b:v 1000k -pix_fmt yuv420p \
    -x265-params "keyint=30:min-keyint=30:scenecut=0:open-gop=0:bframes=0:repeat-headers=1:log-level=error" \
    -f rtsp -rtsp_transport tcp "rtsp://127.0.0.1:$RTSP/h265" > "$CAM/ffmpeg-h265.log" 2>&1 &
  echo $! >> "$CAM/ffmpeg.pids"
}

camera_stop() {
  publishers_stop
  mediamtx_stop
}

hub_run() { # out
  OUT=$1
  PRIV=$QA/private/hub
  rm -rf "$PRIV"
  mkdir -p "$PRIV/hub" "$OUT"
  OUT=$(cd "$OUT" && pwd)
  PORT=19443 UDP=19453 DEV=19483
  # shellcheck source=../2026-10-17-hub-recording/lib.sh
  . "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
  trap 'for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done' EXIT
  : > "$OUT/qa.txt"
  export CAMSTEAD_BRAND_SCAN=off
  (cd "$ROOT/hub" && cargo build -q -p camstead-hub --example live_probe) || exit 1
  start_hub
  say "the hub: $(git -C "$ROOT" log -1 --format='%h') + this change; camera: mediamtx RTSPS :$RTSPS (rtsps_qa.sh camera start)"
  say "the camera's certificate (openssl): $(fingerprint)"
  local fails=0
  view() { # camera stream offers seconds: the viewer's last line
    "$ROOT/hub/target/debug/examples/live_probe" "$API" "$owner" "$1" "$2" "${4:-5}" "${3:-both}" 2>&1 | tail -1
  }
  add() { # json: the reply, then the HTTP code
    curl -ksS -w '\n%{http_code}' -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" \
      -H 'content-type: application/json' -d "$1"
  }
  pinned() { # camera: the certificate the hub keeps for it
    nix shell nixpkgs#sqlite -c sqlite3 "$PRIV/hub/hub.db" \
      "select json_extract(info_json, '\$.tlsPin') from cameras where id = '$1'"
  }
  check() { # what ok
    if [ "$2" = ok ]; then say "  ok: $1"; else say "  FAILED: $1"; fails=$((fails + 1)); fi
  }

  say ""
  say "### The Wyze preset, RTSPS first (host:port: 322 is a privileged port here)"
  local r t0 t1 body wyze link h265 unifi
  t0=$(ms)
  r=$(add "{\"preset\":\"wyze\",\"host\":\"127.0.0.1:$RTSPS\",\"username\":\"$USER_\",\"password\":\"$PASS_\"}")
  t1=$(ms)
  body=$(sed '$d' <<< "$r"); wyze=$(jq -r '.id // empty' <<< "$body")
  say "POST /v1/cameras {preset: wyze}: HTTP $(tail -1 <<< "$r") in $((t1 - t0)) ms: $(jq -c '{name, brand, model, streams: [.streams[] | "\(.id) \(.codec) \(.width)x\(.height)"]}' <<< "$body")"
  [ -n "$wyze" ] || fail "the Wyze preset didn't add"
  cam=$wyze; wait_online
  say "  stored main link: $(nix shell nixpkgs#sqlite -c sqlite3 "$PRIV/hub/hub.db" "select json_extract(info_json, '\$.extra.mainUrl') from cameras where id = '$wyze'")"
  say "  pinned: $(pinned "$wyze")"
  [ "$(pinned "$wyze")" = "$(fingerprint)" ] && check "the pin is the camera's certificate" ok || check "the pin is the camera's certificate" no
  for s in sub main; do
    t=$(view "$wyze" "$s" both 5)
    say "  viewer $s (5 s): $t"
    grep -q 'frames' <<< "$t" || fails=$((fails + 1))
  done

  say ""
  say "### A pasted rtsps:// link: H.265 main, H.264 sub"
  r=$(add "{\"brand\":\"rtsp\",\"host\":\"\",\"username\":\"$USER_\",\"password\":\"$PASS_\",\"name\":\"Pasted\",\"mainUrl\":\"rtsps://127.0.0.1:$RTSPS/h265\",\"subUrl\":\"rtsps://127.0.0.1:$RTSPS/stream1\"}")
  body=$(sed '$d' <<< "$r"); link=$(jq -r '.id // empty' <<< "$body")
  say "POST /v1/cameras {brand: rtsp, mainUrl: rtsps://…/h265}: HTTP $(tail -1 <<< "$r"): $(jq -c '{name, streams: [.streams[] | "\(.id) \(.codec) \(.width)x\(.height)"]}' <<< "$body")"
  [ -n "$link" ] || fail "the pasted link didn't add"
  cam=$link; wait_online
  for spec in "main both" "main h264" "sub both"; do
    set -- $spec
    t=$(view "$link" "$1" "$2" 5)
    say "  viewer $1 offering $2 (5 s): $t"
  done

  say ""
  say "### Manual recordings over TLS: the H.265 main, and the Wyze main with its AAC sound"
  record() { # camera name codec: an 8 s manual recording of main, checked with ffprobe
    local r clip f
    r=$(hub POST "/v1/cameras/$1/recording" '{"stream":"main"}')
    clip=$(jq -r '.clip.id // empty' <<< "$r")
    say "POST …/recording {stream: main} ($2): clip $clip"
    sleep 8
    hub DELETE "/v1/cameras/$1/recording/$clip" > /dev/null
    sleep 2
    f=$PRIV/clip-$2.mp4
    curl -ksS "$API/v1/clips/$clip" -H "Authorization: Bearer $owner" -o "$f"
    say "  clip: $(hub GET "/v1/clips/$clip/meta" | jq -c '{durationMs, sizeBytes, recording, manual}')"
    say "  ffprobe: $(ffprobe -v error -count_frames -show_entries stream=codec_type,codec_name,width,height,sample_rate,nb_read_frames -show_entries format=duration -of compact=p=0:nk=0 "$f" | tr '\n' ' ')"
    ffprobe -v error -select_streams v:0 -show_entries stream=codec_name -of csv=p=0 "$f" | grep -q "$3" &&
      check "the $2 clip is $3 and decodes" ok || check "the $2 clip is $3 and decodes" no
  }
  record "$link" pasted hevc
  record "$wyze" wyze h264
  ffprobe -v error -select_streams a:0 -show_entries stream=codec_name -of csv=p=0 "$PRIV/clip-wyze.mp4" | grep -q aac &&
    check "the camera's AAC came through TLS into the clip" ok || check "the camera's AAC came through TLS into the clip" no

  say ""
  say "### A UniFi Protect link (token path, no login), pasted with ?enableSrtp"
  r=$(add "{\"preset\":\"unifi-protect-link\",\"host\":\"\",\"username\":\"protect\",\"password\":\"\",\"mainUrl\":\"rtsps://127.0.0.1:$RTSPS/AbCdEf123?enableSrtp\"}")
  body=$(sed '$d' <<< "$r"); unifi=$(jq -r '.id // empty' <<< "$body")
  say "POST /v1/cameras {preset: unifi-protect-link}: HTTP $(tail -1 <<< "$r"): $(jq -c '{name, brand}' <<< "$body")"
  if [ -n "$unifi" ]; then
    cam=$unifi; wait_online
    say "  stored: $(nix shell nixpkgs#sqlite -c sqlite3 "$PRIV/hub/hub.db" "select json_extract(info_json, '\$.extra.mainUrl') from cameras where id = '$unifi'")"
    say "  viewer sub (4 s): $(view "$unifi" sub both 4)"
  else
    fails=$((fails + 1))
  fi

  say ""
  say "### A new certificate (a reset camera): refused until the owner accepts it"
  local old new before after change code
  old=$(fingerprint)
  before=$(grep -c 'is reading from path' "$CAM/mediamtx.log" || true)
  cert
  new=$(fingerprint)
  camera_restart
  say "mediamtx started again with a new certificate: $new"
  for _ in $(seq 1 60); do
    change=$(hub GET "/v1/cameras/$wyze" | jq -c '.certificateChanged // empty')
    [ -n "$change" ] && break
    sleep 0.5
  done
  say "  GET /v1/cameras/{wyze}: status $(hub GET "/v1/cameras/$wyze" | jq -r .status), certificateChanged $change"
  [ "$(jq -r .offered <<< "$change")" = "$new" ] && [ "$(jq -r .pinned <<< "$change")" = "$old" ] &&
    check "the camera says which certificate it offers" ok || check "the camera says which certificate it offers" no
  sleep 5
  after=$(grep -c 'is reading from path' "$CAM/mediamtx.log" || true)
  say "  readers mediamtx saw since the change: $((after - before)) (no login goes to an unpinned certificate)"
  say "  mediamtx: $(grep -i 'tls\|certificate' "$CAM/mediamtx.log" | tail -1)"
  r=$(curl -ksS -w '\n%{http_code}' -X POST "$API/v1/cameras/$wyze/live" -H "Authorization: Bearer $owner" \
    -H 'content-type: application/json' -d '{"stream":"sub","sdp":"v=0"}')
  say "  POST …/live: HTTP $(tail -1 <<< "$r") $(sed '$d' <<< "$r")"
  code=$(curl -ksS -o /dev/null -w '%{http_code}' -X POST "$API/v1/cameras/$wyze/certificate" -H "Authorization: Bearer $owner" \
    -H 'content-type: application/json' -d "{\"fingerprint\":\"$(printf 'ab%.0s' $(seq 1 32))\"}")
  say "  POST …/certificate with another fingerprint: HTTP $code"
  t0=$(ms)
  r=$(curl -ksS -w '\n%{http_code}' -X POST "$API/v1/cameras/$wyze/certificate" -H "Authorization: Bearer $owner" \
    -H 'content-type: application/json' -d "{\"fingerprint\":\"$new\"}")
  say "  POST …/certificate with the offered one: HTTP $(tail -1 <<< "$r"), certificateChanged $(sed '$d' <<< "$r" | jq -c '.certificateChanged // "gone"')"
  for c in "$wyze" "$link" "$unifi"; do
    [ -n "$c" ] || continue
    cam=$c; wait_online
    say "  $(hub GET "/v1/cameras/$c" | jq -r .name): online $(( $(ms) - t0 )) ms after the accept, pinned $(pinned "$c")"
  done
  say "  (one accept covers every camera behind the same TLS server: here all three)"
  say "  viewer sub (4 s): $(view "$wyze" sub both 4)"
  [ "$(pinned "$wyze")" = "$new" ] && check "the new certificate is kept" ok || check "the new certificate is kept" no

  say ""
  say "### A refused login over TLS: one try, then 30 minutes"
  before=$(grep -c 'WAR .*failed to authenticate' "$CAM/mediamtx.log" || true)
  config "Changed-Elsewhere-2"
  say "the camera's password changed (mediamtx reloads its file)"
  sleep 2
  # The connected session goes on (a password is checked at DESCRIBE); a
  # new connection is refused. Drop it, as a camera rebooting would.
  camera_restart
  sleep 60
  after=$(grep -c 'WAR .*failed to authenticate' "$CAM/mediamtx.log" || true)
  say "  refused logins mediamtx logged in 60 s: $((after - before)) (one per stream that connects: the two logged-in cameras' warm sub streams; the token path has no login)"
  say "  the Wyze camera: $(hub GET "/v1/cameras/$wyze" | jq -c '{status}')"
  sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep 'login refused' | head -3 | sed 's/^/  hub: /' | tee -a "$OUT/qa.txt"
  config "$PASS_"
  # mediamtx reads its changed file a moment later.
  sleep 3
  say "the password put back on the camera; the hub still waits out its 30 minutes, unless told:"
  r=$(curl -ksS -w '\n%{http_code}' -X PUT "$API/v1/cameras/$wyze/password" -H "Authorization: Bearer $owner" \
    -H 'content-type: application/json' -d "{\"password\":\"$PASS_\"}")
  say "  PUT …/password (a fresh login over TLS with its pin): HTTP $(tail -1 <<< "$r") $(sed '$d' <<< "$r" | jq -c '.error // empty')"
  t0=$(ms)
  cam=$wyze; wait_online
  say "  the Wyze camera online again $(( $(ms) - t0 )) ms later"

  say ""
  say "the hub's log lines with the password: $(grep -c "$PASS_" "$PRIV/hub.log")"
  say "streams that didn't play and checks that failed: $fails; hub log errors: $(sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -c ' ERROR ')"
  sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -E "rtsps|certificate|login refused|camera added|streaming" > "$OUT/hub_rtsps.log"
}

case "${1:-}" in
  camera)
    case "${2:-}" in
      start) camera_start ;;
      stop) camera_stop ;;
      new-cert) cert; camera_restart; echo "certificate: $(fingerprint)" ;;
      password) config "${3:?the new password}" ;;
      *) echo "camera start|stop|new-cert|password <pw>" >&2; exit 2 ;;
    esac
    ;;
  hub) hub_run "${2:?out dir}" ;;
  *) sed -n '2,24p' "$0"; exit 2 ;;
esac
