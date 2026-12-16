#!/usr/bin/env bash
# Automations and time lapse on a fresh hub with two test-pattern cameras
# (README here), from the repo root in `nix develop .#rust`:
#   docs/qa/2026-10-17-automations/automations_qa.sh <out dir> [minutes] [interval s]
#
# The cameras are mediamtx + ffmpeg test patterns, added as `rtsp` cameras:
#   Porch   main 1280x720 20 fps (keyframe 2 s), sub 896x512 10 fps (keyframe 1 s)
#   Garage  one 640x360 10 fps stream (keyframe 1 s) as main and sub
# 1. An automation "Person at the porch" (a person on Porch → a webhook
#    with a secret, and a 15 s clip on Garage) set off by a simulated person
#    (`POST /dev/cameras/{id}/simulate/person`, the real event path). Checks:
#    the run's steps, what the receiver got, the clip (ffprobe), and that a
#    second person within the cooldown doesn't run it again.
# 2. A time lapse on Porch's sub stream: one frame every <interval> s
#    (2 by default) for <minutes> (3 by default) at 30 fps. Checks: the
#    frame count (one per interval), the length, every frame a keyframe,
#    a clean decode, and the clip in History.
# Ports: hub 18843 (UDP 18853, console 18883), RTSP 18854, webhook 18866.
set -uo pipefail
OUT=${1:?out dir}
MINUTES=${2:-3}
INTERVAL=${3:-2}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-17-automations/private/pattern
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=18843 UDP=18853 DEV=18883 RTSP=18854 HOOK=18866
# shellcheck source=lib.sh
. "$ROOT/docs/qa/2026-10-17-automations/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"

printf 'logLevel: warn\nrtspAddress: :%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\npaths:\n  all_others:\n' "$RTSP" > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
publish() { # path size fps kbps gop
  ffmpeg -loglevel error -re -f lavfi -i "testsrc2=size=$2:rate=$3" -vf "noise=alls=12:allf=t" -c:v libx264 \
    -preset ultrafast -tune zerolatency -b:v "$4k" -maxrate "$4k" -bufsize "$((2 * $4))k" -g "$5" -keyint_min "$5" \
    -sc_threshold 0 -pix_fmt yuv420p -f rtsp "rtsp://127.0.0.1:$RTSP/$1" > "$PRIV/ffmpeg-$1.log" 2>&1 &
  pids+=($!)
}
publish porch_main 1280x720 20 2000 40
publish porch_sub 896x512 10 500 10
publish garage 640x360 10 400 10
sleep 2

start_hub
start_sink
add() { # name main sub
  hub POST /v1/cameras "{\"brand\":\"rtsp\",\"host\":\"\",\"username\":\"qa\",\"password\":\"test-pattern\",\"name\":\"$1\",\"mainUrl\":\"rtsp://127.0.0.1:$RTSP/$2\",\"subUrl\":\"rtsp://127.0.0.1:$RTSP/$3\"}" | jq -r .id
}
porch=$(add Porch porch_main porch_sub)
garage=$(add Garage garage garage)
[ -n "$porch" ] && [ "$garage" != null ] || fail "no cameras"
wait_online "$porch"
wait_online "$garage"
say "cameras: Porch $porch (main 1280x720 20 fps, sub 896x512 10 fps), Garage $garage (640x360 10 fps)"
say "disk: $(df -h "$PRIV" | awk 'NR==2 { print $4 " free of " $2 " (" $5 " used)" }'); Clip storage keeps 1 % free"

# ---- 1. an automation ------------------------------------------------------
say ""
say "## 1. A person on the porch → a webhook and a clip on the garage"
rule=$(jq -cn --arg porch "$porch" --arg garage "$garage" --arg url "http://127.0.0.1:$HOOK/porch" '{
  name: "Person at the porch",
  trigger: { kind: "detection", detections: ["person"], cameras: [$porch] },
  cooldownSeconds: 60,
  actions: [
    { action: "webhook", url: $url, header: "X-Camstead-Secret", secret: "qa-hook-secret" },
    { action: "record", camera: $garage, seconds: 15 }
  ] }')
made=$(hub POST /v1/automations "$rule")
id=$(jq -r .id <<< "$made")
[ -n "$id" ] && [ "$id" != null ] || fail "the rule wasn't saved: $made"
printf '%s\n' "$made" | jq . > "$OUT/automation.json"
grep -q qa-hook-secret "$OUT/automation.json" && fail "the secret came back"
say "rule $id saved; shown with hasSecret $(jq -r '.actions[0].hasSecret' <<< "$made"), no secret"
sleep 4 # a pre-roll for the garage clip
t0=$(ms)
dev POST "/dev/cameras/$porch/simulate/person?seconds=3" > /dev/null
run=$(wait_run "$id" 20)
[ "$run" != null ] || fail "the rule didn't run"
t1=$(ms)
printf '%s\n' "$run" | jq . > "$OUT/run.json"
say "ran $((t1 - t0)) ms after the person (polled every 250 ms): $(steps <<< "$run"); ok $(jq -r .ok <<< "$run")"
for _ in $(seq 1 20); do [ -s "$PRIV/webhook.jsonl" ] && break; sleep 0.25; done
hook=$(head -1 "$PRIV/webhook.jsonl")
say "webhook: $(wc -l < "$PRIV/webhook.jsonl") request(s); path $(jq -r .path <<< "$hook"); secret header $(jq -r '.headers["x-camstead-secret"] == "qa-hook-secret"' <<< "$hook"); user agent $(jq -r '.headers["user-agent"]' <<< "$hook")"
jq '.body' <<< "$hook" > "$OUT/webhook_payload.json"
say "payload: automation $(jq -r .body.automation.name <<< "$hook"), cause $(jq -r '.body.cause | "\(.kind) \(.detection) on \(.cameraName)"' <<< "$hook")"

# A second person within the cooldown: no second run.
sleep 5
dev POST "/dev/cameras/$porch/simulate/person?seconds=2" > /dev/null
sleep 3
again=$(hub GET "/v1/automations/$id" | jq -r .lastRun.at)
say "a second person 8 s later: lastRun $( [ "$again" = "$(jq -r .at <<< "$run")" ] && echo unchanged || echo CHANGED ), webhook requests $(wc -l < "$PRIV/webhook.jsonl") (cooldown 60 s)"

# The garage's clip: titled with the rule, ~3 s pre-roll + 15 s.
clip=""
for _ in $(seq 1 120); do
  clip=$(hub GET "/v1/clips?cameraId=$garage" | jq -c '[.clips[] | select(.title == "Person at the porch")][0]')
  [ "$clip" != null ] && [ "$(jq -r .recording <<< "$clip")" = false ] && break
  sleep 0.5
done
[ "$clip" != null ] || fail "no clip on the garage"
cid=$(jq -r .id <<< "$clip")
curl -ksS "$API/v1/clips/$cid" -H "Authorization: Bearer $owner" -o "$PRIV/garage_clip.mp4"
probe=$(ffprobe -v error -count_packets -select_streams v:0 -show_entries stream=nb_read_packets -show_entries format=duration \
  -of default=nw=1:nk=1 "$PRIV/garage_clip.mp4" | tr '\n' ' ')
say "garage clip: title \"$(jq -r .title <<< "$clip")\", durationMs $(jq -r .durationMs <<< "$clip"), $(jq -r .sizeBytes <<< "$clip") bytes, kinds $(jq -c .kinds <<< "$clip"), thumbnail $(jq -r .hasThumbnail <<< "$clip"); ffprobe frames, seconds: $probe; decode errors $(ffmpeg -v error -i "$PRIV/garage_clip.mp4" -f null - 2>&1 | wc -l)"
# A test run: no conditions, the same steps.
test=$(hub POST "/v1/automations/$id/test")
say "test run: $(steps <<< "$test") (cause $(jq -r .cause.kind <<< "$test")); webhook requests now $(wc -l < "$PRIV/webhook.jsonl")"

# ---- 2. a time lapse --------------------------------------------------------
say ""
say "## 2. A time lapse: Porch's sub stream, one frame every $INTERVAL s for $MINUTES min at 30 fps"
want=$(( (MINUTES * 60 + INTERVAL - 1) / INTERVAL ))
settings=$(jq -cn --argjson i "$INTERVAL" --argjson m "$MINUTES" '{intervalSeconds:$i, spanMinutes:$m, fps:30, stream:"sub", daily:null}')
hub PUT "/v1/cameras/$porch/timelapse" "$settings" > /dev/null
started=$(hub POST "/v1/cameras/$porch/timelapse/start")
printf '%s\n' "$started" | jq . > "$OUT/timelapse_start.json"
lapse=$(jq -r .running.clipId <<< "$started")
[ -n "$lapse" ] && [ "$lapse" != null ] || fail "no time lapse: $started"
say "started: clip $lapse, ends $(jq -r .running.endsAt <<< "$started")"
sleep 30
mid=$(hub GET "/v1/cameras/$porch/timelapse")
say "after 30 s: frames $(jq -r .running.frames <<< "$mid"), capturing $(jq -r .running.capturing <<< "$mid"); in History: $(hub GET "/v1/clips?cameraId=$porch" | jq -c "[.clips[] | select(.id == \"$lapse\") | {timelapse, kept, recording, durationMs}][0]")"
# Played while it grows (fMP4): the part so far decodes.
curl -ksS "$API/v1/clips/$lapse" -H "Authorization: Bearer $owner" -o "$PRIV/lapse_growing.mp4"
say "the file so far: $(ffprobe -v error -count_packets -select_streams v:0 -show_entries stream=nb_read_packets -of csv=p=0 "$PRIV/lapse_growing.mp4") frames, decode errors $(ffmpeg -v error -i "$PRIV/lapse_growing.mp4" -f null - 2>&1 | wc -l)"
for _ in $(seq 1 $(( MINUTES * 60 + 60 ))); do
  [ "$(hub GET "/v1/cameras/$porch/timelapse" | jq -r .running)" = null ] && break
  sleep 1
done
done_clip=$(hub GET "/v1/clips/$lapse/meta")
printf '%s\n' "$done_clip" | jq . > "$OUT/timelapse_clip.json"
say "done: durationMs $(jq -r .durationMs <<< "$done_clip"), $(jq -r .sizeBytes <<< "$done_clip") bytes, timelapse $(jq -r .timelapse <<< "$done_clip"), kept $(jq -r .kept <<< "$done_clip"), recording $(jq -r .recording <<< "$done_clip"), thumbnail $(jq -r .hasThumbnail <<< "$done_clip")"
check_lapse timelapse "$lapse" "$want" 30
# Not on the timeline (its length isn't the time it covers).
day=$(hub GET "/v1/cameras/$porch/timeline?date=$(TZ=UTC date +%F)&sources=hub" | jq "[.items[] | select(.clipId == \"$lapse\")] | length")
say "on the timeline: $day item(s) (expected 0)"

sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -E "automation|time lapse|recording clip|clip done" > "$OUT/hub_automations.log"
grep -q qa-hook-secret "$PRIV/hub.log" && say "THE SECRET IS IN THE HUB'S LOG"
say ""
say "hub log lines with errors: $(sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -c ' ERROR ')"
exit 0
