#!/usr/bin/env bash
# G.711 from the Hikvision and Dahua drivers (ADR 0050, 0053, 0054): their
# tests' fake devices (`fake_isapi`, `fake_dahua`) in front of test patterns
# whose sound is each brand's default, Hikvision's µ-law on
# /Streaming/Channels/101 and 102, Dahua's A-law on /cam/realmonitor, added
# by brand to a fresh hub (--no-cloud). Checked: capabilities.audio, live
# sound at headless Chrome (the console's soak with audio=1: Opus packets,
# the beeps and the bed heard) and a manual recording's G.711 (ffprobe, the
# beeps against the flashes). From the repo root, in `nix develop .#rust`:
#   docs/qa/2026-10-18-g711/brands_qa.sh <out dir>
# Ports: hub 19543 (UDP 19553, console 19583), RTSP 19564 (RTP
# 19566-19567), fake ISAPI 19570 (HTTPS 19571), fake Dahua 19580.
set -uo pipefail
OUT=${1:?out dir}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-18-g711/private/brands
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=19543 UDP=19553 DEV=19583 RTSP=19564 ISAPI=19570 DAHUA=19580
# shellcheck source=../2026-10-17-hub-recording/lib.sh
. "$ROOT/docs/qa/2026-10-17-hub-recording/lib.sh"
# shellcheck source=../2026-10-17-clip-audio-export/av.sh
. "$ROOT/docs/qa/2026-10-17-clip-audio-export/av.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
fails=0
check() { # condition-result message
  if [ "$1" = 0 ]; then say "ok: $2"; else say "FAILED: $2"; fails=$((fails + 1)); fi
}

printf 'logLevel: warn\nrtspAddress: :%s\nrtpAddress: :%s\nrtcpAddress: :%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\napi: no\npaths:\n  all_others:\n' \
  "$RTSP" $((RTSP + 2)) $((RTSP + 3)) > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
publish() { # path size fps gop audio-codec
  local graph="testsrc2=size=$2:rate=$3,drawbox=x=0:y=0:w=iw:h=ih:color=white:t=fill:enable=lt(mod(t\,2)\,0.1)[out0];aevalsrc=exprs=if(lt(mod(t\,2)\,0.1)\,0.5*sin(2*PI*1000*t)\,0.05*sin(2*PI*440*t)):s=8000:c=mono:n=160[out1]"
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "$graph" -c:v libx264 -preset ultrafast -tune zerolatency \
    -g "$4" -keyint_min "$4" -sc_threshold 0 -pix_fmt yuv420p -c:a "$5" -ar 8000 -ac 1 \
    -f rtsp "rtsp://127.0.0.1:$RTSP/$1" >> "$PRIV/ffmpeg-${1//\//_}.log" 2>&1 &
  pids+=($!)
}
publish Streaming/Channels/101 1280x720 20 40 pcm_mulaw
publish Streaming/Channels/102 640x360 10 10 pcm_mulaw
publish cam/realmonitor 640x360 10 10 pcm_alaw
ffmpeg -nostdin -loglevel error -f lavfi -i testsrc2=size=640x360 -frames:v 1 -y "$PRIV/snap.jpg"
(cd "$ROOT/hub" && cargo build -q -p camstead-hikvision --example fake_isapi && cargo build -q -p camstead-dahua --example fake_dahua) || exit 1
"$ROOT/hub/target/debug/examples/fake_isapi" --http-port "$ISAPI" --https-port $((ISAPI + 1)) --rtsp-port "$RTSP" \
  --snapshot "$PRIV/snap.jpg" > "$PRIV/fake_isapi.log" 2>&1 &
pids+=($!)
"$ROOT/hub/target/debug/examples/fake_dahua" --port "$DAHUA" --rtsp-port "$RTSP" --password qa-dahua-pass \
  --main-codec H.264 --snapshot "$PRIV/snap.jpg" > "$PRIV/fake_dahua.log" 2>&1 &
pids+=($!)
sleep 2
for p in Streaming/Channels/101 Streaming/Channels/102 cam/realmonitor; do
  say "$p as ffprobe reads it: $(ffprobe -v error -show_entries stream=codec_name,sample_rate -of compact=p=0 "rtsp://127.0.0.1:$RTSP/$p" | tr '\n' ' ')"
done

start_hub
say "the hub: $(cd "$ROOT" && git log -1 --format='%h') + this change"
hik=$(hub POST /v1/cameras "{\"brand\":\"hikvision\",\"host\":\"127.0.0.1:$((ISAPI + 1))\",\"username\":\"admin\",\"password\":\"Camstead-QA-2026\",\"name\":\"Hik\"}" | jq -r .id)
dah=$(hub POST /v1/cameras "{\"brand\":\"dahua\",\"host\":\"127.0.0.1:$DAHUA\",\"username\":\"admin\",\"password\":\"qa-dahua-pass\",\"name\":\"Dahua\"}" | jq -r .id)
for cam in "$hik" "$dah"; do
  [ -n "$cam" ] && [ "$cam" != null ] || fail "a camera wasn't added"
  wait_online
done
sleep 4
# Hikvision: its µ-law live and in a recording. Dahua: mediamtx answers PLAY
# on the driver's `/cam/realmonitor?channel=1&subtype=1` with RTP-Info URLs
# that leave the query out, so no track's start can be matched and sound
# can't be lined up with video (real Dahua cameras send `url=trackID=0;…`):
# the hub must go on with its video, without sound, as before ADR 0050.
for spec in "$hik:Hik:pcm_mulaw:sound" "$dah:Dahua:pcm_alaw:video"; do
  IFS=: read -r cam name codec expect <<< "$spec"
  c=$(hub GET "/v1/cameras/$cam")
  say ""
  say "### $name ($(jq -r .brand <<< "$c")): capabilities.audio $(jq .capabilities.audio <<< "$c"), talk $(jq .capabilities.talk <<< "$c")"
  google-chrome-stable --headless=new --disable-gpu --no-first-run --user-data-dir="$PRIV/chrome-$name" \
    --autoplay-policy=no-user-gesture-required "http://127.0.0.1:$DEV/?soak=sub&seconds=20&audio=1&camera=$cam" \
    > "$PRIV/chrome-$name.log" 2>&1 &
  chrome=$!
  pids+=($chrome)
  manual=$(hub POST "/v1/cameras/$cam/recording" '{"stream":"sub"}' | jq -r .clip.id)
  sleep 22
  hub DELETE "/v1/cameras/$cam/recording/$manual" > /dev/null
  kill "$chrome" 2> /dev/null
  last=$(sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | sed -n 's/.*dev report report=//p' | grep '"soak"' | grep -v '"done"' |
    jq -c --arg id "$cam" 'select(.camera == $id)' | tail -1)
  say "live, the last second: $(jq -c '{second, frames, size, audio}' <<< "$last")"
  sleep 2
  curl -ksS "$API/v1/clips/$manual" -H "Authorization: Bearer $owner" -o "$PRIV/$name.mp4"
  a=$(streams_of "$PRIV/$name.mp4" | awk '$1 == "audio"')
  v=$(streams_of "$PRIV/$name.mp4" | awk '$1 == "video"')
  s=$(sync_of "$PRIV/$name.mp4")
  e=$(decode_errors "$PRIV/$name.mp4")
  say "manual recording (sub, 20 s): video $(cut -d' ' -f2- <<< "${v:-none}") | audio $(cut -d' ' -f2- <<< "${a:-none}") | sync $s | decode errors $e"
  if [ "$expect" = sound ]; then
    [ "$(jq .capabilities.audio <<< "$c")" = true ]
    check $? "$name has sound"
    [ "$(jq '.audio.packets > 600 and .audio.beep >= 20 and .audio.bed > .audio.beep and .frames > 100' <<< "$last")" = true ]
    check $? "$name: live sound reaches the viewer (Opus), the beeps and the bed heard"
    [ "$(cut -d' ' -f2 <<< "$a")" = "$codec" ] && [ "$(cut -d' ' -f2 <<< "$s")" -ge 8 ] && [ "$e" = 0 ]
    check $? "$name: the recording keeps the camera's $codec, its beeps with their flashes"
  else
    say "hub: $(sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep "without sound source=$name/" | head -1 | sed 's/^.*WARN //')"
    [ "$(jq '.frames > 100' <<< "$last")" = true ] && [ -n "$v" ] && [ -z "$a" ] && [ "$e" = 0 ]
    check $? "$name: video goes on, without the sound mediamtx's RTP-Info can't place"
  fi
done
say ""
say "failures: $fails"
exit "$fails"
