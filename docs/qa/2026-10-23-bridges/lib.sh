# Shared by the bridges' QA scripts (README here): a fresh hub and its
# owner, adds, a headless Chrome soak, events, and the leak checks.
# Source it after setting ROOT, PRIV (gitignored), OUT, PORT, UDP and DEV.
API=https://127.0.0.1:$PORT
pids=()
fails=0
: > "$OUT/${QA_TXT:-qa.txt}"
say() { printf '%s\n' "$*" | tee -a "$OUT/${QA_TXT:-qa.txt}"; }
fail() { say "FAILED: $*"; exit 1; }
check() { # check <name> <command…>: PASS or FAIL, counted
  local name=$1
  shift
  if "$@"; then say "PASS  $name"; else say "FAIL  $name"; fails=$((fails + 1)); fi
}
cleanup() { for p in "${pids[@]}"; do kill "$p" 2> /dev/null; done; }
trap cleanup EXIT
hub() { # method path [json]: as the hub's owner
  curl -ksS -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" -H 'content-type: application/json' ${3:+-d "$3"}
}
add() { hub POST /v1/cameras "$1"; }
log() { sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log"; }
wait_for() { # seconds command…
  local until=$((SECONDS + $1))
  shift
  while ((SECONDS < until)); do "$@" && return 0; sleep 0.5; done
  return 1
}
online() { [ "$(hub GET "/v1/cameras/$1" | jq -r .status)" = online ]; }
kinds() { hub GET "/v1/events?cameraId=$1" | jq -c '[.events[].kind] | unique'; }
has_kind() { kinds "$1" | jq -e --arg k "$2" 'index($k) != null' > /dev/null; }

start_hub() { # a fresh hub on PRIV/hub, home only, its owner paired (RUST_LOG from HUB_LOG)
  rm -rf "$PRIV/hub"
  RUST_LOG=${HUB_LOG:-info,str0m=warn} "$ROOT/hub/target/debug/camstead-hub" \
    --data-dir "$PRIV/hub" --no-cloud --port "$PORT" --udp-port "$UDP" --dev-http "127.0.0.1:$DEV" run \
    > "$PRIV/hub.log" 2>&1 &
  pids+=($!)
  for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
  local link code
  link=$("$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hub" --port "$PORT" pair 2> /dev/null |
    grep -o 'camstead://pair?[^ ]*' | head -1)
  code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
  owner=$(hub POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | jq -r .token)
  [ -n "$owner" ] && [ "$owner" != null ] || fail "the owner couldn't pair"
  # The shared disk is nearly full: Clip storage keeps 1 % free here.
  hub PUT /v1/storage/target \
    '{"target":{"kind":"hub"},"retentionDays":30,"hubDays":2,"whenFull":"delete_oldest","keepFreePercent":1}' > /dev/null
}

soak() { # camera stream seconds: headless Chrome on the hub's console, with sound; the last second's report
  local cam=$1 stream=$2 secs=$3 chrome tmp
  tmp=$(mktemp -d /dev/shm/csbq.XXXX)
  TMPDIR=$tmp google-chrome-stable --headless=new ${CHROME_FLAGS:-} --disable-gpu --no-first-run \
    --user-data-dir="$tmp/profile" --autoplay-policy=no-user-gesture-required \
    "http://127.0.0.1:$DEV/?soak=$stream&seconds=$secs&audio=1&camera=$cam" > "$PRIV/chrome-$cam-$stream.log" 2>&1 &
  chrome=$!
  pids+=($chrome)
  for _ in $(seq 1 $((secs + 30))); do
    log | grep -q "\"soak\":\"$stream\"[^}]*\"camera\":\"$cam\"[^}]*\"done\":true" && break
    sleep 1
  done
  kill "$chrome" 2> /dev/null
  sleep 1
  rm -rf "$tmp"
  log | sed -n 's/.*dev report report=//p' | grep '"soak"' | grep -v '"done"' |
    jq -c --arg s "$stream" --arg c "$cam" 'select(.soak == $s and .camera == $c)' | tail -1
}

soak_check() { # name camera [want sound: 1|0]: a 20 s soak (SOAK_SECS), frames, and sound where the camera has it
  local name=$1 cam=$2 sound=${3:-1} last
  last=$(soak "$cam" sub "${SOAK_SECS:-20}")
  say "$name, the last second of a ${SOAK_SECS:-20} s soak: $(jq -c '{second, frames, size, state, audio: (.audio // {} | {packets, samples, concealed})}' <<< "${last:-null}")"
  check "$name: live frames in headless Chrome for ${SOAK_SECS:-20} s" \
    test "$(jq -r '(.second >= ((env.SOAK_SECS // "20") | tonumber) - 2) and .frames > 50 and .state == "connected"' <<< "${last:-null}")" = true
  if [ "$sound" = 1 ]; then
    check "$name: sound in headless Chrome" test "$(jq -r '(.audio.packets // 0) > 300' <<< "${last:-null}")" = true
  fi
}

probe_check() { # name camera codec: the hub's headless WebRTC viewer (live_probe, str0m) for SOAK_SECS,
  # offering `codec` (h265 where headless Chrome has no H.265 over WebRTC): frames, Opus sound, ffprobe's codec
  local name=$1 cam=$2 codec=$3 out secs=${SOAK_SECS:-20}
  out=$("$ROOT/hub/target/debug/examples/live_probe" "$API" "$owner" "$cam" sub "$secs" "$codec" "$PRIV/probe-$cam.annexb" 2>&1 | tail -3 | tr '\n' ' ')
  say "$name, live_probe for $secs s: $out"
  local frames sound probed
  frames=$(sed -n 's/.*received [A-Za-z0-9]*: \([0-9]*\) frames.*/\1/p' <<< "$out")
  sound=$(sed -n 's/.*sound: \([0-9]*\) Opus frames.*/\1/p' <<< "$out")
  probed=$(ffprobe -v error -f "$([ "$codec" = h265 ] && echo hevc || echo h264)" -show_entries stream=codec_name,width,height -of csv=p=0 "$PRIV/probe-$cam.annexb" 2> /dev/null | head -1)
  say "$name, ffprobe of what came: ${probed:-nothing}"
  check "$name: live frames at the hub's headless viewer for $secs s ($frames)" test "${frames:-0}" -gt $((secs * 7))
  check "$name: the frames are $codec ($probed)" sh -c "printf '%s' '$probed' | grep -q '^$([ "$codec" = h265 ] && echo hevc || echo h264)'"
  check "$name: sound at the hub's headless viewer (${sound:-0} Opus frames)" test "${sound:-0}" -gt $((secs * 30))
}

no_leaks() { # name secret…: none of them in the hub's log or in the cameras' stored details
  local name=$1
  shift
  local pattern="" s
  for s in "$@"; do pattern+=" -e $s"; done
  # shellcheck disable=SC2086
  check "$name: nothing secret in the hub's log" sh -c "! sed 's/\x1b\[[0-9;]*m//g' '$PRIV/hub.log' | grep -q -F $pattern"
  sqlite3 "$PRIV/hub/hub.db" "select info_json from cameras" > "$PRIV/info_json.txt" 2> /dev/null
  # shellcheck disable=SC2086
  check "$name: nothing secret in the cameras' stored details" sh -c "test -s '$PRIV/info_json.txt' && ! grep -q -F $pattern '$PRIV/info_json.txt'"
}
