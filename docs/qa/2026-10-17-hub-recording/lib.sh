# Shared by hub_recording_qa.sh and real_camera_qa.sh (README here): a fresh
# hub, its owner, and the checks on what it recorded. Source it after
# setting ROOT, PRIV (gitignored), OUT, PORT, UDP and DEV.
API=https://127.0.0.1:$PORT
pids=()
say() { printf '%s\n' "$*" | tee -a "$OUT/qa.txt"; }
fail() { say "FAILED: $*"; exit 1; }
hub() { # method path [json]: as the hub's owner
  curl -ksS -X "$1" "$API$2" -H "Authorization: Bearer ${owner:-}" -H 'content-type: application/json' ${3:+-d "$3"}
}
ms() { date +%s%3N; }
iso() { date -u -d "@$(( $1 / 1000 )).$(printf '%03d' $(( $1 % 1000 )))" +%Y-%m-%dT%H:%M:%S.%3NZ; }
iso_ms() { date -d "$1" +%s%3N; }

start_hub() { # a fresh hub on PRIV/hub, home only, its owner paired
  (cd "$ROOT/hub" && cargo build -q -p camstead-hub) || exit 1
  RUST_LOG=info,str0m=warn,camstead_hub::local_recording=debug "$ROOT/hub/target/debug/camstead-hub" \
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
  # This machine's disk is shared and over 90 % full: with Clip storage's
  # default (keep 10 % free) the hub's disk guard deletes the oldest
  # segments every minute, as it should. QA keeps 1 % free instead.
  hub PUT /v1/storage/target \
    '{"target":{"kind":"hub"},"retentionDays":30,"hubDays":2,"whenFull":"delete_oldest","keepFreePercent":1}' > /dev/null
  say "disk: $(df -h "$PRIV" | awk 'NR==2 { print $4 " free of " $2 " (" $5 " used)" }'); Clip storage keeps 1 % free"
}

wait_online() {
  for _ in $(seq 1 80); do [ "$(hub GET "/v1/cameras/$cam" | jq -r .status)" = online ] && return; sleep 0.5; done
  fail "the camera isn't online"
}

plan() { # record stream days [schedule json]
  local body
  body=$(jq -cn --arg r "$1" --arg s "$2" --argjson d "$3" --argjson sch "${4:-null}" \
    '{record:$r,stream:$s,retentionDays:$d,schedule:$sch}')
  hub PUT "/v1/cameras/$cam/local-recording" "$body"
}

# Every continuous segment from <from ms> to <to ms>, paged through
# GET /v1/cameras/{id}/segments: id startMs durationMs sizeBytes stream? per line.
segments() {
  local at=$1 to=$2 page n last
  : > "$PRIV/segments.tsv"
  while [ "$at" -lt "$to" ]; do
    page=$(hub GET "/v1/cameras/$cam/segments?at=$(iso "$at")&limit=50")
    n=$(printf '%s' "$page" | jq '.segments | length')
    [ "$n" -gt 0 ] || break
    printf '%s' "$page" | jq -r '.segments[] | [.id, .startedAt, .durationMs, .sizeBytes, .recording] | @tsv' |
      while IFS=$'\t' read -r id started dur size rec; do
        printf '%s\t%s\t%s\t%s\t%s\n' "$id" "$(iso_ms "$started")" "$dur" "$size" "$rec"
      done >> "$PRIV/segments.tsv"
    last=$(tail -1 "$PRIV/segments.tsv")
    at=$(( $(cut -f2 <<< "$last") + $(cut -f3 <<< "$last") + 1 ))
  done
  sort -u -k2,2n "$PRIV/segments.tsv" -o "$PRIV/segments.tsv"
  awk -F'\t' -v to="$to" '$2 < to' "$PRIV/segments.tsv" > "$PRIV/segments.in"
  mv "$PRIV/segments.in" "$PRIV/segments.tsv"
}

# Downloads each segment, ffprobes it, and prints the contiguity table and
# the totals for a phase from <from ms> to <to ms> (wall time).
check_segments() { # name from to
  local name=$1 from=$2 to=$3 prev_end="" sum=0 holes=0 hole_n=0 overlap=0 n=0 mismatch=0 first="" lastend=0
  segments "$from" "$to"
  say ""
  say "### $name: segments from $(iso "$from") to $(iso "$to")"
  say "# | start (UTC) | durationMs | ffprobe s | frames | sizeBytes | hole before ms"
  while IFS=$'\t' read -r id start dur size rec; do
    [ "$rec" = true ] && continue
    n=$((n + 1))
    curl -ksS "$API/v1/clips/$id" -H "Authorization: Bearer $owner" -o "$PRIV/seg.mp4"
    local probe secs frames hole=""
    probe=$(ffprobe -v error -count_packets -select_streams v:0 -show_entries stream=nb_read_packets \
      -show_entries format=duration -of default=nw=1:nk=1 "$PRIV/seg.mp4" | tr '\n' ' ')
    frames=$(cut -d' ' -f1 <<< "$probe")
    secs=$(cut -d' ' -f2 <<< "$probe")
    rm -f "$PRIV/seg.mp4"
    # ffprobe's length against the hub's (to the millisecond, give or take one frame).
    local fms
    fms=$(awk -v s="$secs" 'BEGIN { printf "%d", s * 1000 + 0.5 }')
    [ $(( fms > dur ? fms - dur : dur - fms )) -le 100 ] || mismatch=$((mismatch + 1))
    if [ -n "$prev_end" ]; then
      hole=$(( start - prev_end ))
      if [ "$hole" -gt 0 ]; then holes=$((holes + hole)); [ "$hole" -gt 1000 ] && hole_n=$((hole_n + 1)); fi
      [ "$hole" -lt 0 ] && overlap=$((overlap - hole))
    else
      first=$start
    fi
    sum=$((sum + dur))
    prev_end=$((start + dur))
    lastend=$prev_end
    say "$n | $(iso "$start") | $dur | $secs | $frames | $size | ${hole:--}"
  done < "$PRIV/segments.tsv"
  [ "$n" -gt 0 ] || { say "no segments"; return; }
  local wall=$((to - from)) span=$((lastend - first))
  say ""
  say "$name totals: $n segments; sum of durations ${sum} ms; first to last ${span} ms; wall ${wall} ms"
  say "$name: first segment starts $((first - from)) ms after the phase began; last ends $((to - lastend)) ms before it ended"
  say "$name: holes between segments ${holes} ms (${hole_n} over 1 s), overlaps ${overlap} ms; ffprobe vs durationMs mismatches: ${mismatch}"
  printf '%s %s %s %s %s %s\n' "$n" "$sum" "$span" "$wall" "$holes" "$mismatch" > "$PRIV/$name.totals"
}

gaps_of() { # date: the gap items the timeline lists
  hub GET "/v1/cameras/$cam/timeline?date=$1&sources=hub" |
    jq -r '.items[] | select(.source == "gap") | "gap \(.start) → \(.end) \(.reason)\(if .ongoing then " (ongoing)" else "" end)"'
}

timeline_summary() { # date [sources]
  local t
  t=$(hub GET "/v1/cameras/$cam/timeline?date=$1${2:+&sources=$2}")
  printf '%s\n' "$t" > "$OUT/timeline_$1.json"
  say "timeline $1 (sources: $(printf '%s' "$t" | jq -c .sources))"
  printf '%s' "$t" | jq -r '.items[] |
    if .source == "continuous" then "  continuous \(.start) → \(.end) \(.stream) \(.segments) segments\(if .recording then " (recording)" else "" end)"
    elif .source == "clip" then "  clip \(.start) → \(.end) \(if .manual then "manual recording" else (.kinds | join(",")) end)"
    elif .source == "event" then "  event \(.start) \(.kind) (no video)"
    elif .source == "sd" then "  sd card \(.start) → \(.end)"
    elif .source == "cloud" then "  cloud \(.start) → \(.end) \(.kind)"
    else "  gap \(.start) → \(.end) \(.reason)\(if .ongoing then " (ongoing)" else "" end)" end' | tee -a "$OUT/qa.txt"
}

hub_log() { # what the hub logged about continuous recording
  sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" |
    grep -E "continuous recording|continuous segment done|rtsp: |streaming|clip done|recording clip|capturing" > "$OUT/hub_recorder.log"
}
