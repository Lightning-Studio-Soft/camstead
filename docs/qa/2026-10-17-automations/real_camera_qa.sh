#!/usr/bin/env bash
# Automations and time lapse on the test camera through a fresh hub
# (README here), from the repo root, holding the shared camera lock:
#   CAM_USER=… CAM_PASS=… nix develop .#rust -c app/tool/lock.sh camera \
#     docs/qa/2026-10-17-automations/real_camera_qa.sh <out dir> [host] [minutes] [interval s]
# (CAM_USER defaults to admin; admin with an empty CAM_PASS is a reset
# camera's factory login).
#
# Never a sound: no siren step, no siren command. One request at a time
# (this script waits for each answer; the hub serializes its own).
# Frames show a real home: every file with video or pictures stays in the
# gitignored private/real folder, and the videos are deleted at the end.
#
# 1. Two QA presets where the camera points ("QA home") and a little to the
#    right ("QA away"); the camera goes back to "QA home" and must be where
#    it started, to the motor step.
# 2. A time lapse on the sub stream: one frame every <interval> s (10) for
#    <minutes> (10) at 30 fps.
# 3. An automation "Motion → QA away and back": motion on the camera → a
#    webhook, "QA away", then "QA home" 20 s later. The stimulus is the
#    camera's day and night setting switched to black and white and back
#    (the picture changes all over; docs/qa/2026-10-17-detection), up to
#    three times; the setting is read back and put back as it was.
# 4. The time lapse checked (frames, length, keyframes, decode).
# Whatever happens, the exit puts the camera back: the rule deleted, the
# camera turned to "QA home" (where it started) before the presets are
# deleted, the day and night setting as found, the camera removed from the
# QA hub. Ports: hub 18943 (UDP 18953, console 18983), webhook 18966.
set -uo pipefail
OUT=${1:?out dir}
HOST=${2:?pass the camera address}
MINUTES=${3:-10}
INTERVAL=${4:-10}
PASS=${CAM_PASS-}
CAM_USER=${CAM_USER:-admin}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-17-automations/private/real
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=18943 UDP=18953 DEV=18983 HOOK=18966
# shellcheck source=lib.sh
. "$ROOT/docs/qa/2026-10-17-automations/lib.sh"
: > "$OUT/qa.txt"
cam="" start="" home="" away="" id="" was=""

position() { dev GET "/dev/cameras/$cam/ptz" | jq -c '[.pan, .tilt]'; }
until_at() { # [pan,tilt] seconds: true once the camera is there (two reads 1 s apart agree)
  local last="" now
  for _ in $(seq 1 "$2"); do
    now=$(position)
    [ "$now" = "$1" ] && [ "$last" = "$1" ] && return 0
    last=$now
    sleep 1
  done
  return 1
}
day_night() { # the setting as the camera has it now (read twice when the first read fails)
  local v
  for _ in 1 2 3; do
    v=$(hub GET "/v1/cameras/$cam/settings/display" | jq -r '.fields[]? | select(.id == "dayNight") | .value')
    [ -n "$v" ] && { printf '%s' "$v"; return; }
    sleep 2
  done
}
set_day_night() { # value: PATCHed from what the camera has now; the answer kept in PRIV
  local now t0 code
  now=$(day_night)
  [ "$now" = "$1" ] && return
  t0=$(ms)
  code=$(curl -ksS -o "$PRIV/patch_$(ms).json" -w '%{http_code}' -X PATCH "$API/v1/cameras/$cam/settings/display" \
    -H "Authorization: Bearer $owner" -H 'content-type: application/json' \
    -d "$(jq -cn --arg v "$1" --arg e "$now" '{field:"dayNight", value:$v, expected:$e}')")
  say "  dayNight $now → $1: HTTP $code in $(( $(ms) - t0 )) ms"
}

# The camera as it was found, whatever happened.
restore() {
  trap - EXIT
  if [ -n "$cam" ]; then
    [ -n "$id" ] && hub DELETE "/v1/automations/$id" > /dev/null
    hub POST "/v1/cameras/$cam/timelapse/stop" > /dev/null
    if [ -n "$home" ]; then
      hub POST "/v1/cameras/$cam/ptz" "{\"action\":\"preset\",\"preset\":$home}" > /dev/null
      until_at "$start" 40 || say "NOT BACK AT $start: $(position)"
    fi
    for p in $away $home; do hub DELETE "/v1/cameras/$cam/ptz/presets/$p" > /dev/null; sleep 1; done
    [ -n "$was" ] && [ "$(day_night)" != "$was" ] && set_day_night "$was"
    local after
    after=$(hub GET "/v1/cameras/$cam/ptz/presets")
    printf '%s\n' "$after" > "$PRIV/presets_after.json"
    say "restored: presets $(jq -c '[.presets[]? | .name]' <<< "$after") (found $(jq -c '[.presets[]? | .name]' <<< "${found:-{\}}")), dayNight $(day_night) (found ${was:-?}), position $(position) (found ${start:-?})"
    hub DELETE "/v1/cameras/$cam" > /dev/null
  fi
  sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -E "automation|time lapse|event started|recording clip" > "$OUT/hub_automations.log"
  grep -q qa-real-secret "$PRIV/hub.log" && say "THE SECRET IS IN THE HUB'S LOG"
  say "hub log lines with errors: $(sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -c ' ERROR ')"
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
  # Videos and pictures of a real home don't stay: the checks are done.
  rm -f "$PRIV"/*.mp4 "$PRIV"/hub/clips/* "$PRIV"/hub/snapshots/*
}
trap restore EXIT

start_hub
start_sink
added=$(hub POST /v1/cameras "$(jq -cn --arg h "$HOST" --arg p "$PASS" --arg u "$CAM_USER" '{host:$h, username:$u, password:$p}')")
cam=$(jq -r .id <<< "$added")
[ -n "$cam" ] && [ "$cam" != null ] || { cam=""; fail "the camera wasn't added: $(jq -c .error <<< "$added")"; }
wait_online "$cam"
say "camera: $(jq -r '"\(.model) \(.firmware)"' <<< "$added") at $HOST, id $cam; ptz $(jq -c .capabilities.ptz <<< "$added"); single stream $(hub GET "/v1/cameras/$cam/timelapse" | jq -r .singleStream)"
was=$(day_night)

# ---- 1. presets ------------------------------------------------------------
start=$(position)
found=$(hub GET "/v1/cameras/$cam/ptz/presets")
printf '%s\n' "$found" > "$PRIV/presets_before.json"
say "found: position $start, presets $(jq -c '[.presets[] | .name]' <<< "$found"), dayNight $was"
home=$(hub POST "/v1/cameras/$cam/ptz/presets" '{"name":"QA home"}' | jq -r '.id // empty')
[ -n "$home" ] || fail "QA home not saved"
hub POST "/v1/cameras/$cam/ptz" '{"action":"move","direction":"right","speed":16}' > /dev/null
sleep 1.5
hub POST "/v1/cameras/$cam/ptz" '{"action":"stop"}' > /dev/null
sleep 3
away_at=$(position)
away=$(hub POST "/v1/cameras/$cam/ptz/presets" '{"name":"QA away"}' | jq -r '.id // empty')
[ -n "$away" ] || fail "QA away not saved"
hub POST "/v1/cameras/$cam/ptz" "{\"action\":\"preset\",\"preset\":$home}" > /dev/null
until_at "$start" 30 || fail "the camera didn't come back to $start: $(position)"
say "presets: QA home ($home) at $start, QA away ($away) at $away_at; back at QA home: $(position)"
sleep 5 # the pan's motion ends before anything listens

# ---- 2. the time lapse starts -------------------------------------------------
want=$(( (MINUTES * 60 + INTERVAL - 1) / INTERVAL ))
settings=$(jq -cn --argjson i "$INTERVAL" --argjson m "$MINUTES" '{intervalSeconds:$i, spanMinutes:$m, fps:30, stream:"sub", daily:null}')
hub PUT "/v1/cameras/$cam/timelapse" "$settings" > /dev/null
started=$(hub POST "/v1/cameras/$cam/timelapse/start")
lapse=$(jq -r '.running.clipId // empty' <<< "$started")
[ -n "$lapse" ] || fail "no time lapse: $started"
lapse_t0=$(ms)
say "time lapse $lapse: sub, one frame every $INTERVAL s for $MINUTES min at 30 fps, ends $(jq -r .running.endsAt <<< "$started")"

# ---- 3. the automation ------------------------------------------------------
rule=$(jq -cn --arg c "$cam" --arg url "http://127.0.0.1:$HOOK/motion" --argjson away "$away" --argjson home "$home" '{
  name: "Motion → QA away and back",
  trigger: { kind: "detection", detections: ["motion"], cameras: [$c] },
  cooldownSeconds: 600,
  actions: [
    { action: "webhook", url: $url, header: "X-Camstead-Secret", secret: "qa-real-secret" },
    { action: "preset", camera: "trigger", preset: $away },
    { action: "preset", camera: "trigger", preset: $home, delaySeconds: 20 }
  ] }')
id=$(hub POST /v1/automations "$rule" | jq -r '.id // empty')
[ -n "$id" ] || fail "the rule wasn't saved"
other=$([ "$was" = "Black&White" ] && echo Color || echo "Black&White")
say "rule $id; the stimulus: dayNight $was → $other → $was"
run=null
for try in 1 2 3; do
  t0=$(ms)
  say "try $try:"
  set_day_night "$other"
  sleep 4
  set_day_night "$was"
  say "  dayNight read back: $(day_night)"
  run=$(wait_run "$id" 25)
  [ "$run" != null ] && break
  sleep 15
done
say "events on the camera so far: $(hub GET "/v1/events?cameraId=$cam&limit=20" | jq -c '[.events[] | "\(.kind) \(.startedAt[11:19])"]')"
if [ "$run" != null ]; then
  printf '%s\n' "$run" | jq . > "$OUT/run.json"
  say "ran at $(jq -r '.at[11:23]' <<< "$run") UTC, $(( $(date -d "$(jq -r .at <<< "$run")" +%s%3N) - t0 )) ms after the stimulus began: cause $(jq -r '.cause | "\(.kind) \(.detection)"' <<< "$run"); $(steps <<< "$run"); ok $(jq -r .ok <<< "$run")"
  hook=$(head -1 "$PRIV/webhook.jsonl")
  say "webhook: $(wc -l < "$PRIV/webhook.jsonl") request(s), secret header $(jq -r '.headers["x-camstead-secret"] == "qa-real-secret"' <<< "$hook"), cause $(jq -c '.body.cause | del(.eventId, .cameraId)' <<< "$hook")"
  # lastRun is written when the run ends: after its last step, 20 s after
  # the turn to QA away.
  say "position when the run ended: $(position) (QA away is $away_at)"
  if until_at "$start" 40; then say "back at $(position) by the rule's last step (started at $start)"; else say "NOT BACK: $(position), started at $start"; fi
  sleep 5
  say "the rule's motion while it turned: $(sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -c 'automation held back') run(s) held back (running or cooldown)"
else
  say "NO RUN: the camera reported no motion to the hub for the stimulus"
fi

# ---- 4. the time lapse ---------------------------------------------------------
for _ in $(seq 1 $(( MINUTES * 60 + 120 ))); do
  [ "$(hub GET "/v1/cameras/$cam/timelapse" | jq -r .running)" = null ] && break
  sleep 1
done
meta=$(hub GET "/v1/clips/$lapse/meta")
say "time lapse done after $(( ($(ms) - lapse_t0) / 1000 )) s: durationMs $(jq -r .durationMs <<< "$meta"), $(jq -r .sizeBytes <<< "$meta") bytes, kept $(jq -r .kept <<< "$meta"), timelapse $(jq -r .timelapse <<< "$meta"), thumbnail $(jq -r .hasThumbnail <<< "$meta")"
check_lapse timelapse "$lapse" "$want" 30
exit 0
