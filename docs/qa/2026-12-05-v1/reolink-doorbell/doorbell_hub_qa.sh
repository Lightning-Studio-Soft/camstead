#!/usr/bin/env bash
# The owner's Reolink doorbell through a fresh hub on this machine, step by
# step (README here). The hub keeps running between steps; its data, logs,
# pictures and clips go to private/hub-run (gitignored: they show a real
# home and LAN addresses). From the repository root:
#   doorbell_hub_qa.sh start                 a fresh hub (--no-cloud), the owner paired, a push sink
#   doorbell_hub_qa.sh restart               the hub again on its data (a new HUB_BIN), cameras kept
#   doorbell_hub_qa.sh discover              GET /v1/discovery: what it finds at <host>
#   lock doorbell_hub_qa.sh add              POST /v1/cameras with the doorbell's `test` login (brand reolink)
#   tlock doorbell_hub_qa.sh tapo-add        the Tapo C100 too (preset tapo, its Camera Account), for one walk-by
#   WHICH=tapo doorbell_hub_qa.sh <step>     a step on the Tapo instead (info, snapshot, live, record, events, clips…)
#   doorbell_hub_qa.sh info|snapshot|codec|ptz|talk|sounds|light|siren
#   doorbell_hub_qa.sh live <sub|main> <s>   headless Chrome on the hub console's soak, with sound
#   doorbell_hub_qa.sh record <events|continuous|off>
#   doorbell_hub_qa.sh clips                 the clips and today's timeline; ffprobe of the newest of each
#   doorbell_hub_qa.sh away|home             the mode; pushes land at the sink
#   doorbell_hub_qa.sh events                the hub's events and the pushes the sink got
#   doorbell_hub_qa.sh soak <seconds>        a long viewer on sub (background it); stalls counted by `soakstats`
#   doorbell_hub_qa.sh soakstats             the soak's seconds, frames and stalls
#   doorbell_hub_qa.sh status                the camera's status, now
#   doorbell_hub_qa.sh stop                  the camera removed, the hub stopped
# Never a sound through the doorbell's speaker: no siren, quick reply, chime
# test or talk from here (people hear it at the door). `lock` is the
# doorbell's lock with its login sourced in it:
#   app/tool/lock.sh doorbell bash -c 'set -a; . ~/.config/camstead/doorbell.env; set +a; exec "$0" "$@"' docs/qa/2026-12-05-v1/reolink-doorbell/doorbell_hub_qa.sh add
# `tlock`: app/tool/lock.sh tapo with ~/.config/camstead/tapo.env sourced the same way.
# The password reaches curl on stdin only. HOST: the doorbell's address (by
# hand, never in git); PORT 18743, UDP 18744, DEV 18745, SINK 18746.
set -uo pipefail
CMD=${1:?command}
ROOT=$(git rev-parse --show-toplevel)
HERE=$ROOT/docs/qa/2026-12-05-v1/reolink-doorbell
P=$HERE/private/hub-run
HOST=${HOST:?set HOST to the camera address}
PORT=${PORT:-18743} UDP=${UDP:-18744} DEV=${DEV:-18745} SINK=${SINK:-18746}
API=https://127.0.0.1:$PORT
HUB=${HUB_BIN:-$P/bin/camstead-hub}
# This machine on the camera's network: the push sink listens there.
ME=$(ip -4 route get "$HOST" | grep -o 'src [0-9.]*' | cut -d" " -f2)
mkdir -p "$P"
say() { printf '%s %s\n' "$(date -u +%T)" "$*" | sed -E 's/192\.168\.[0-9]+\.[0-9]+/<lan>/g' | tee -a "$P/steps.txt"; }
st() { cat "$P/$1" 2>/dev/null; }
owner=$(st owner)
# WHICH=tapo: the Tapo C100 on the same hub (its id in private/hub-run/tapo).
cam=$(st "${WHICH:-cam}")
hub() { local m=$1 u=$2 d=${3:-}; shift 2; [ $# -gt 0 ] && shift; curl -ksS -X "$m" "$API$u" -H "Authorization: Bearer $owner" -H 'content-type: application/json' ${d:+-d "$d"} "$@"; }
jq() { command jq "$@"; }
log() { sed 's/\x1b\[[0-9;]*m//g' "$P/hub.log"; }
probe() { ffprobe -v error -show_entries stream=codec_name,width,height,sample_rate,r_frame_rate:format=duration,format_name -of compact=p=0 "$1" 2>&1 | tr '\n' ' '; }
add_body() { # password: the add request on stdout (for curl's stdin)
  jq -nc --arg host "$HOST" --arg u "$DOORBELL_USER" --arg p "$1" '{brand: "reolink", host: $host, username: $u, password: $p}'
}

case $CMD in
start)
  [ -f "$P/hub.pid" ] && kill -0 "$(cat "$P/hub.pid")" 2>/dev/null && { say "a hub runs already (pid $(cat "$P/hub.pid"))"; exit 1; }
  curl -sk -o /dev/null --max-time 2 "$API/v1/hub" && { say "something answers on $PORT"; exit 1; }
  rm -rf "$P/data" "$P/chrome-"* "$P/pushes.log"
  mkdir -p "$P/data" "$P/bin"
  [ -n "${HUB_BIN:-}" ] || cp -f "${BUILT:-$HOME/dev/camstead/hub/target/debug/camstead-hub}" "$P/bin/camstead-hub"
  # The push sink: each POST's time and size (UnifiedPush to a private address over http).
  cat > "$P/sink.py" <<'PY'
import http.server, sys, time
class H(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        n = int(self.headers.get("content-length") or 0); self.rfile.read(n)
        with open(sys.argv[2], "a") as f: f.write(f"{time.strftime('%H:%M:%S', time.gmtime())} {self.path} {n} bytes ttl={self.headers.get('TTL')} urgency={self.headers.get('Urgency')}\n")
        self.send_response(201); self.end_headers()
    def log_message(self, *a): pass
http.server.HTTPServer((sys.argv[3], int(sys.argv[1])), H).serve_forever()
PY
  : > "$P/pushes.log"
  nix shell nixpkgs#python3 -c python3 -I "$P/sink.py" "$SINK" "$P/pushes.log" "$ME" > "$P/sink.log" 2>&1 &
  echo $! > "$P/sink.pid"
  RUST_LOG=${RUST_LOG:-info,str0m=warn,camstead_reolink=debug,camstead_onvif=debug,camstead_tapo=debug,camstead_media=debug} \
    "$HUB" --data-dir "$P/data" --no-cloud --port "$PORT" --udp-port "$UDP" --dev-http "127.0.0.1:$DEV" run > "$P/hub.log" 2>&1 &
  echo $! > "$P/hub.pid"
  for _ in $(seq 1 80); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
  link=$("$HUB" --data-dir "$P/data" --port "$PORT" pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1)
  code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
  owner=$(curl -ksS -X POST "$API/v1/pair" -H 'content-type: application/json' -d "{\"code\":\"$code\",\"deviceName\":\"Doorbell QA (curl)\",\"platform\":\"desktop\"}" | jq -r .token)
  printf '%s' "$owner" > "$P/owner"
  # Pushes: UnifiedPush to the sink, with throwaway keys.
  ec=$(nix shell nixpkgs#openssl -c sh -c 'openssl ecparam -name prime256v1 -genkey -noout | openssl ec -pubout -outform DER 2>/dev/null' | tail -c 65 | base64 -w0 | tr '+/' '-_' | tr -d '=')
  x=$(head -c 32 /dev/urandom | base64 -w0 | tr '+/' '-_' | tr -d '=')
  au=$(head -c 16 /dev/urandom | base64 -w0 | tr '+/' '-_' | tr -d '=')
  r=$(hub PUT /v1/devices/current/push "{\"provider\":\"unifiedpush\",\"token\":\"http://$ME:$SINK/up\",\"publicKey\":\"$x\",\"webPush\":{\"p256dh\":\"$ec\",\"auth\":\"$au\"}}" -w ' HTTP %{http_code}')
  say "hub $("$HUB" --version 2>&1) up (pid $(cat "$P/hub.pid")), owner paired: $([ -n "$owner" ] && [ "$owner" != null ] && echo yes || echo NO), push registered:$r"
  ;;
restart)
  # The old hub holds its data's lock until it has exited, after its port closes.
  old=$(cat "$P/hub.pid" 2>/dev/null)
  [ -n "$old" ] && kill -INT "$old" 2>/dev/null
  for _ in $(seq 1 120); do [ -n "$old" ] && kill -0 "$old" 2>/dev/null || break; sleep 0.5; done
  [ -n "${HUB_BIN:-}" ] || cp -f "${BUILT:-$HOME/dev/camstead/hub/target/debug/camstead-hub}" "$P/bin/camstead-hub"
  RUST_LOG=${RUST_LOG:-info,str0m=warn,camstead_reolink=debug,camstead_onvif=debug,camstead_tapo=debug,camstead_media=debug} \
    "$HUB" --data-dir "$P/data" --no-cloud --port "$PORT" --udp-port "$UDP" --dev-http "127.0.0.1:$DEV" run >> "$P/hub.log" 2>&1 &
  echo $! > "$P/hub.pid"
  for _ in $(seq 1 80); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
  say "hub restarted (pid $(cat "$P/hub.pid")): $(hub GET /v1/cameras | jq -c '[.cameras[]? // .[]? | {name, status}]')"
  ;;
discover)
  t=$SECONDS
  r=$(hub GET /v1/discovery)
  printf '%s\n' "$r" > "$P/discovery.json"
  say "discovery ($((SECONDS - t)) s): $(jq -c --arg h "$HOST" '[.devices[] | select(.host == $h)]' <<< "$r"); $(jq '.devices | length' <<< "$r") devices in all"
  ;;
wrong)
  r=$(add_body "wrong-$(head -c 4 /dev/urandom | od -An -tx1 | tr -d ' \n')" | curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' -d @- -w '\n%{http_code}')
  say "wrong password: HTTP $(tail -1 <<< "$r") $(head -1 <<< "$r" | jq -c .error)"
  ;;
add)
  t=$SECONDS
  r=$(add_body "$DOORBELL_PASS" | curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' -d @- -w '\n%{http_code}')
  body=$(head -1 <<< "$r")
  printf '%s\n' "$body" > "$P/added.json"
  id=$(jq -r '.id // empty' <<< "$body")
  say "add: HTTP $(tail -1 <<< "$r") in $((SECONDS - t)) s; $(jq -c '{error, brand, model, firmware: .firmware, streams: [.streams[]? | {id, codec, width, height, fps}], capabilities}' <<< "$body")"
  [ -n "$id" ] && printf '%s' "$id" > "$P/cam"
  ;;
tapo-add)
  t=$SECONDS
  r=$(jq -nc --arg host "${TAPO_HOST:?set TAPO_HOST}" --arg u "$TAPO_CAM_USER" --arg p "$TAPO_CAM_PASS" '{preset: "tapo", host: $host, username: $u, password: $p, name: "Tapo QA"}' |
    curl -ksS -X POST "$API/v1/cameras" -H "Authorization: Bearer $owner" -H 'content-type: application/json' -d @- -w '\n%{http_code}')
  body=$(head -1 <<< "$r")
  id=$(jq -r '.id // empty' <<< "$body")
  say "tapo add: HTTP $(tail -1 <<< "$r") in $((SECONDS - t)) s; $(jq -c '{error, brand, model, capabilities: (.capabilities | {detections, audio, talk})}' <<< "$body")"
  [ -n "$id" ] && printf '%s' "$id" > "$P/tapo"
  ;;
info | status)
  r=$(hub GET "/v1/cameras/$cam")
  printf '%s\n' "$r" > "$P/camera.json"
  if [ "$CMD" = status ]; then say "status: $(jq -c '{status, statusReason: .statusReason}' <<< "$r")"; else say "camera: $(jq -c 'del(.host, .id, .serial, .mac)' <<< "$r")"; fi
  ;;
snapshot)
  for s in sub main; do
    t=$(date +%s%N)
    http=$(curl -ksS -o "$P/snapshot-$s.jpg" -w '%{http_code} %{content_type} %{size_download}' "$API/v1/cameras/$cam/snapshot?stream=$s" -H "Authorization: Bearer $owner")
    say "snapshot $s: $http in $((($(date +%s%N) - t) / 1000000)) ms; $(probe "$P/snapshot-$s.jpg")"
  done
  ;;
codec) say "codec: $(hub GET "/v1/cameras/$cam/codec")" ;;
ptz) say "ptz presets: $(hub GET "/v1/cameras/$cam/ptz/presets" '' -w ' HTTP %{http_code}')" ;;
sounds) r=$(hub GET "/v1/cameras/$cam/sounds" '' -w '\n%{http_code}'); printf '%s\n' "$r" > "$P/sounds.json"; say "sounds: HTTP $(tail -1 <<< "$r") $(head -1 <<< "$r" | head -c 1500)" ;;
light) r=$(hub GET "/v1/cameras/$cam/light-settings" '' -w '\n%{http_code}'); say "light settings: HTTP $(tail -1 <<< "$r") $(head -1 <<< "$r" | head -c 800)" ;;
siren) r=$(hub GET "/v1/cameras/$cam/siren-settings" '' -w '\n%{http_code}'); say "siren settings (read only): HTTP $(tail -1 <<< "$r") $(head -1 <<< "$r" | head -c 800)" ;;
talk) say "talk: capabilities.talk=$(hub GET "/v1/cameras/$cam" | jq -c '.capabilities.talk') audio=$(hub GET "/v1/cameras/$cam" | jq -c '.capabilities.audio')" ;;
live)
  s=${2:-sub} secs=${3:-20}
  rm -rf "$P/chrome-$s"
  google-chrome-stable --headless=new --disable-gpu --no-first-run --user-data-dir="$P/chrome-$s" --autoplay-policy=no-user-gesture-required \
    "http://127.0.0.1:$DEV/?soak=$s&seconds=$secs&audio=1&camera=$cam" > "$P/chrome-$s.log" 2>&1 &
  c=$!
  sleep $((secs + 12))
  kill "$c" 2>/dev/null
  wait "$c" 2>/dev/null
  rep=$(log | sed -n 's/.*dev report report=//p' | grep "\"soak\":\"$s\"" | grep -v '"done"' | jq -c --arg c "$cam" 'select(.camera == $c)' 2>/dev/null)
  last=$(tail -1 <<< "$rep")
  first=$(head -1 <<< "$rep")
  fps=$(jq -s 'if length > 5 then ((.[-1].frames - .[4].frames) / ((.[-1].sinceStartMs - .[4].sinceStartMs) / 1000) * 10 | round / 10) else null end' <<< "$rep")
  say "live $s ${secs}s: first $(jq -c '{second, frames, size, state}' <<< "$first"), last $(jq -c '{second, frames, dropped, size, state, audio}' <<< "$last"), steady fps $fps"
  ;;
record)
  m=${2:-events}
  say "recording $m: $(hub PUT "/v1/cameras/$cam/local-recording" "{\"record\":\"$m\",\"stream\":\"sub\",\"retentionDays\":1,\"schedule\":null,\"audio\":true}" | jq -c '{plan, audio, status}')"
  ;;
clips)
  r=$(hub GET "/v1/clips?cameraId=$cam&limit=50")
  printf '%s\n' "$r" > "$P/clips.json"
  say "clips: $(jq -c '[.clips[] | {kinds, durationMs, recording, manual}]' <<< "$r" | head -c 600)"
  c=$(jq -r '[.clips[] | select(.recording == false)][0].id // empty' <<< "$r")
  if [ -n "$c" ]; then
    curl -ksS -o "$P/clip-event.mp4" "$API/v1/clips/$c" -H "Authorization: Bearer $owner"
    say "newest clip: $(probe "$P/clip-event.mp4")"
  fi
  d=$(date +%F)
  tl=$(hub GET "/v1/cameras/$cam/timeline?date=$d&sources=hub")
  printf '%s\n' "$tl" > "$P/timeline.json"
  say "timeline: $(jq -c '[.items[] | {source, start, end, segments, kind, reason}] | .[-8:]' <<< "$tl" | head -c 900)"
  at=$(date -u -d '-90 sec' +%FT%TZ)
  seg=$(hub GET "/v1/cameras/$cam/segments?at=$at&limit=2")
  sid=$(jq -r '.segments[0].id // empty' <<< "$seg")
  if [ -n "$sid" ]; then
    curl -ksS -o "$P/clip-segment.mp4" "$API/v1/clips/$sid" -H "Authorization: Bearer $owner"
    say "24/7 segment at $at: $(jq -c '.segments[0] | {durationMs, sizeBytes, continuous, stream}' <<< "$seg"); $(probe "$P/clip-segment.mp4")"
  fi
  ;;
away | home) say "mode: $(hub PUT /v1/mode "{\"mode\":\"$CMD\"}" | jq -c .)" ;;
events)
  r=$(hub GET "/v1/events?cameraId=$cam&limit=200")
  printf '%s\n' "$r" > "$P/events.json"
  say "events: $(jq -c '[.events[] | .kind] | group_by(.) | map({(.[0]): length}) | add' <<< "$r"); newest $(jq -c '.events[:3] | map({kind, startedAt, endedAt, hasClip})' <<< "$r")"
  say "pushes at the sink: $(wc -l < "$P/pushes.log"); last: $(tail -2 "$P/pushes.log" | tr '\n' ';')"
  ;;
soak)
  secs=${2:-3600}
  rm -rf "$P/chrome-soak"
  date -u +%s > "$P/soak.start"
  google-chrome-stable --headless=new --disable-gpu --no-first-run --user-data-dir="$P/chrome-soak" --autoplay-policy=no-user-gesture-required \
    "http://127.0.0.1:$DEV/?soak=sub&seconds=$secs&audio=1&camera=$cam" > "$P/chrome-soak.log" 2>&1 &
  echo $! > "$P/soak.pid"
  say "soak started: sub, $secs s (chrome pid $(cat "$P/soak.pid"))"
  # The page reports "done" but Chrome stays open: stopped after the soak.
  sleep $((secs + 15))
  kill "$(cat "$P/soak.pid")" 2>/dev/null
  ;;
soakstats)
  rep=$(log | sed -n 's/.*dev report report=//p' | grep '"soak":"sub"' | grep -v '"done"' | jq -c --arg c "$cam" 'select(.camera == $c)' 2>/dev/null)
  # The soak's own run: from its last "second":1.
  rep=$(awk '/"second":1,/{buf=""} {buf=buf $0 "\n"} END{printf "%s", buf}' <<< "$rep")
  say "soak: $(jq -sc '. as $a | {seconds: length, frames: .[-1].frames, dropped: .[-1].dropped, fps: ((.[-1].frames - .[0].frames) / ((.[-1].sinceStartMs - .[0].sinceStartMs) / 1000) * 10 | round / 10), stalledSeconds: ([range(1; length) as $i | select(.[$i].frames == .[$i-1].frames)] | length), longestStall: ([foreach range(1; $a | length) as $i (0; if $a[$i].frames == $a[$i-1].frames then . + 1 else 0 end)] | max), states: (map(.state) | unique), sizes: (map(.size) | unique), audioPackets: .[-1].audio.packets}' <<< "$rep")"
  ;;
stop)
  [ -n "$cam" ] && hub DELETE "/v1/cameras/$cam" > /dev/null
  rm -f "$P/cam"
  for f in hub sink soak; do sig=INT; [ $f = hub ] || sig=TERM; [ -f "$P/$f.pid" ] && kill -$sig "$(cat "$P/$f.pid")" 2>/dev/null; rm -f "$P/$f.pid"; done
  sleep 2
  say "stopped; $(log | grep -c ' ERROR ') ERROR lines, $(log | grep -ci panic) panics in the hub log; password in the log: $(grep -c -F -- "${DOORBELL_PASS:-no-password-given}" "$P/hub.log")"
  ;;
*) echo "unknown command $CMD"; exit 2 ;;
esac
