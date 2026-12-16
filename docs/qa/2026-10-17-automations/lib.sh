# Shared by automations_qa.sh and real_camera_qa.sh (README here): a fresh
# hub and its owner, a webhook receiver, and the checks on a time lapse.
# Source it after setting ROOT, PRIV (gitignored), OUT, PORT, UDP, DEV and
# HOOK (the receiver's port).
API=https://127.0.0.1:$PORT
pids=()
say() { printf '%s\n' "$*" | tee -a "$OUT/qa.txt"; }
fail() { say "FAILED: $*"; exit 1; }
hub() { # method path [json]: as the hub's owner
  curl -ksS -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" -H 'content-type: application/json' ${3:+-d "$3"}
}
dev() { # method path: the hub's loopback console
  curl -sS -X "$1" "http://127.0.0.1:$DEV$2"
}
ms() { date +%s%3N; }

start_hub() { # a fresh hub on PRIV/hub, home only, its owner paired
  (cd "$ROOT/hub" && cargo build -q -p camstead-hub) || exit 1
  RUST_LOG=info,str0m=warn "$ROOT/hub/target/debug/camstead-hub" \
    --data-dir "$PRIV/hub" --no-cloud --port "$PORT" --udp-port "$UDP" --dev-http "127.0.0.1:$DEV" run \
    > "$PRIV/hub.log" 2>&1 &
  pids+=($!)
  for _ in $(seq 1 60); do curl -sk -o /dev/null "$API/v1/hub" && break; sleep 0.5; done
  local link code
  link=$("$ROOT/hub/target/debug/camstead-hub" --data-dir "$PRIV/hub" --port "$PORT" pair 2>/dev/null |
    grep -o 'camstead://pair?[^ ]*' | head -1)
  code=$(printf '%s' "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
  owner=$(hub POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"Owner (QA script)\",\"platform\":\"desktop\"}" | jq -r .token)
  [ -n "$owner" ] && [ "$owner" != null ] || fail "the owner couldn't pair"
  # The shared disk is over 90 % full: with Clip storage's default (keep
  # 10 % free) the disk guard would delete the clips (hub/AGENTS.md Traps).
  hub PUT /v1/storage/target \
    '{"target":{"kind":"hub"},"retentionDays":30,"hubDays":2,"whenFull":"delete_oldest","keepFreePercent":1}' > /dev/null
}

start_sink() { # the webhook receiver on HOOK, its requests in PRIV/webhook.jsonl
  : > "$PRIV/webhook.jsonl"
  python3 -I "$ROOT/docs/qa/2026-10-17-automations/webhook_sink.py" "$HOOK" "$PRIV/webhook.jsonl" &
  pids+=($!)
  for _ in $(seq 1 40); do curl -s -o /dev/null -X POST "http://127.0.0.1:$HOOK/ready" && break; sleep 0.25; done
  : > "$PRIV/webhook.jsonl"
}

wait_online() { # camera id
  for _ in $(seq 1 120); do [ "$(hub GET "/v1/cameras/$1" | jq -r .status)" = online ] && return; sleep 0.5; done
  fail "camera $1 isn't online"
}

wait_run() { # rule id [seconds]: its lastRun, once there
  local run
  for _ in $(seq 1 $(( ${2:-30} * 4 ))); do
    run=$(hub GET "/v1/automations/$1" | jq -c .lastRun)
    [ "$run" != null ] && { printf '%s' "$run"; return; }
    sleep 0.25
  done
  printf 'null'
}

steps() { # a run's results, one line
  jq -r '[.results[] | "\(.action) \(.outcome)\(if .reason then " (\(.reason))" else "" end)"] | join(", ")'
}

# A time lapse's file, checked: frames (each a keyframe), its length, the
# frame rate, and a full decode. Prints one line and leaves PRIV/<name>.mp4.
check_lapse() { # name clip-id expected-frames fps
  local name=$1 clip=$2 want=$3 fps=$4 probe frames secs rate types decode
  curl -ksS "$API/v1/clips/$clip" -H "Authorization: Bearer $owner" -o "$PRIV/$name.mp4"
  probe=$(ffprobe -v error -count_packets -select_streams v:0 -show_entries stream=nb_read_packets,r_frame_rate,width,height \
    -show_entries format=duration -of json "$PRIV/$name.mp4")
  printf '%s\n' "$probe" > "$OUT/${name}_ffprobe.json"
  frames=$(jq -r '.streams[0].nb_read_packets' <<< "$probe")
  secs=$(jq -r '.format.duration' <<< "$probe")
  rate=$(jq -r '.streams[0].r_frame_rate' <<< "$probe")
  types=$(ffprobe -v error -select_streams v:0 -show_entries frame=pict_type -of csv=p=0 "$PRIV/$name.mp4" | sort | uniq -c | tr -s ' ' | tr '\n' ' ')
  decode=$(ffmpeg -v error -i "$PRIV/$name.mp4" -f null - 2>&1 | wc -l)
  say "$name: frames $frames (expected $want ± 1), ${secs} s at $rate (expected $(awk -v f="$want" -v r="$fps" 'BEGIN { printf "%.2f", f / r }') s), $(jq -r '"\(.streams[0].width)x\(.streams[0].height)"' <<< "$probe"), frame types: $types, decode errors: $decode"
  [ $(( frames > want ? frames - want : want - frames )) -le 1 ] || say "$name: FRAME COUNT OFF"
  [ "$decode" = 0 ] || say "$name: DECODE ERRORS"
}
