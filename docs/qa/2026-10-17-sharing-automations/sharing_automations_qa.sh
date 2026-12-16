#!/usr/bin/env bash
# Automations v2 and Share device on a fresh hub with two test-pattern
# cameras (README here), from the repo root in `nix develop .#rust`:
#   docs/qa/2026-10-17-sharing-automations/sharing_automations_qa.sh <out dir>
#
# The cameras are mediamtx + ffmpeg test patterns added as `rtsp` cameras
# (Porch and Driveway, 640x360 10 fps, keyframe 1 s). Detections are the
# hub console's simulated ones (`POST /dev/cameras/{id}/simulate/person`,
# the real event path). Times are the hub's own (real) clock.
# 1. "Someone walks up": all of {a person on Porch, then on Driveway}
#    within 30 s, in order → a webhook. Two detections 8 s apart run it;
#    35 s apart, or the wrong way round, they don't.
# 2. "Porch, if Driveway saw someone": a person on Porch, if Driveway saw
#    a person in the last 20 s → a webhook. Without, and with.
# 3. Any of {Porch, Driveway} → runs on either; its cooldown holds the second.
# 4. Share device over the real HTTPS API: a guest for 24 h with live view
#    only, history refused, then history only, live refused, then removed.
# Ports: hub 18943 (UDP 18953, console 18983), RTSP 18954, webhook 18966.
set -uo pipefail
OUT=${1:?out dir}
ROOT=$(git rev-parse --show-toplevel)
PRIV=$ROOT/docs/qa/2026-10-17-sharing-automations/private/pattern
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=18943 UDP=18953 DEV=18983 RTSP=18954 HOOK=18966
# shellcheck source=../2026-10-17-automations/lib.sh
. "$ROOT/docs/qa/2026-10-17-automations/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
hooks() { # how many requests reached path $1
  grep -c "\"path\": \"$1\"" "$PRIV/webhook.jsonl" 2>/dev/null || true
}
last() { # a rule's lastRun.at
  hub GET "/v1/automations/$1" | jq -r '.lastRun.at // "never"'
}
person() { # camera id: a person for 2 s
  dev POST "/dev/cameras/$1/simulate/person?seconds=2" > /dev/null
}

printf 'logLevel: warn\nrtspAddress: :%s\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\npaths:\n  all_others:\n' "$RTSP" > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
for path in porch driveway; do
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=640x360:rate=10" -c:v libx264 -preset ultrafast \
    -tune zerolatency -b:v 400k -g 10 -keyint_min 10 -sc_threshold 0 -pix_fmt yuv420p \
    -f rtsp "rtsp://127.0.0.1:$RTSP/$path" > "$PRIV/ffmpeg-$path.log" 2>&1 &
  pids+=($!)
done
sleep 2

start_hub
start_sink
add() { # name path
  hub POST /v1/cameras "{\"brand\":\"rtsp\",\"host\":\"\",\"username\":\"qa\",\"password\":\"test-pattern\",\"name\":\"$1\",\"mainUrl\":\"rtsp://127.0.0.1:$RTSP/$2\",\"subUrl\":\"rtsp://127.0.0.1:$RTSP/$2\"}" | jq -r .id
}
porch=$(add Porch porch)
driveway=$(add Driveway driveway)
[ -n "$porch" ] && [ "$driveway" != null ] || fail "no cameras"
wait_online "$porch"
wait_online "$driveway"
say "cameras: Porch $porch, Driveway $driveway (640x360 10 fps test patterns)"

# ---- 1. all of two cameras within a window, in order ------------------------
say ""
say "## 1. A person on Porch, then on Driveway, within 30 s"
rule=$(jq -cn --arg p "$porch" --arg d "$driveway" --arg url "http://127.0.0.1:$HOOK/walk" '{
  name: "Someone walks up",
  trigger: { kind: "combined", match: "all", withinSeconds: 30, inOrder: true,
             triggers: [ { kind: "detection", detections: ["person"], cameras: [$p] },
                         { kind: "detection", detections: ["person"], cameras: [$d] } ] },
  cooldownSeconds: 10,
  actions: [ { action: "webhook", url: $url } ] }')
made=$(hub POST /v1/automations "$rule")
walk=$(jq -r .id <<< "$made")
[ -n "$walk" ] && [ "$walk" != null ] || fail "the rule wasn't saved: $made"
printf '%s\n' "$made" | jq . > "$OUT/rule_walk.json"
person "$porch"
sleep 3
say "Porch alone: last run $(last "$walk"), webhooks $(hooks /walk)"
sleep 5
t0=$(ms)
person "$driveway"
run=$(wait_run "$walk" 15)
t1=$(ms)
[ "$run" != null ] || fail "two detections 8 s apart didn't run it"
printf '%s\n' "$run" | jq . > "$OUT/run_walk.json"
say "Driveway 8 s later: ran $((t1 - t0)) ms after it (polled every 250 ms): $(steps <<< "$run"); cause $(jq -r '"\(.cause.detection) on \(.cause.cameraName)"' <<< "$run"); webhooks $(hooks /walk)"
first=$(jq -r .at <<< "$run")
sleep 12 # past the cooldown
person "$porch"
say "Porch again (waiting 35 s)…"
sleep 35
person "$driveway"
sleep 4
say "Driveway 35 s after Porch (outside the window): last run $( [ "$(last "$walk")" = "$first" ] && echo unchanged || echo CHANGED ), webhooks $(hooks /walk)"
sleep 2
person "$driveway"
sleep 6
person "$porch"
sleep 4
say "Driveway, then Porch 6 s later (the wrong order): last run $( [ "$(last "$walk")" = "$first" ] && echo unchanged || echo CHANGED ), webhooks $(hooks /walk)"
[ "$(hooks /walk)" = 1 ] || say "UNEXPECTED: the rule ran outside its window or order"
hub PATCH "/v1/automations/$walk" '{"enabled":false}' > /dev/null

# ---- 2. a condition on another camera ---------------------------------------
say ""
say "## 2. A person on Porch, if Driveway saw a person in the last 20 s"
rule=$(jq -cn --arg p "$porch" --arg d "$driveway" --arg url "http://127.0.0.1:$HOOK/cond" '{
  name: "Porch, if Driveway saw someone",
  trigger: { kind: "detection", detections: ["person"], cameras: [$p] },
  conditions: { cameras: [ { camera: $d, state: "seen", detections: ["person"], withinSeconds: 20 } ] },
  cooldownSeconds: 10,
  actions: [ { action: "webhook", url: $url } ] }')
made=$(hub POST /v1/automations "$rule")
cond=$(jq -r .id <<< "$made")
[ -n "$cond" ] && [ "$cond" != null ] || fail "the rule wasn't saved: $made"
printf '%s\n' "$made" | jq . > "$OUT/rule_condition.json"
sleep 25 # Driveway's last person is older than 20 s
person "$porch"
sleep 4
say "Porch, Driveway's last person over 20 s ago: last run $(last "$cond"), webhooks $(hooks /cond)"
person "$driveway"
sleep 5
person "$porch"
run=$(wait_run "$cond" 10)
say "Driveway, then Porch 5 s later: $( [ "$run" != null ] && echo "ran: $(steps <<< "$run")" || echo "DIDN'T RUN" ), webhooks $(hooks /cond)"
hub PATCH "/v1/automations/$cond" '{"enabled":false}' > /dev/null

# ---- 3. any of ----------------------------------------------------------------
say ""
say "## 3. Any of: a person on Porch or on Driveway (cooldown 10 s)"
rule=$(jq -cn --arg p "$porch" --arg d "$driveway" --arg url "http://127.0.0.1:$HOOK/any" '{
  name: "Either camera",
  trigger: { kind: "combined", match: "any",
             triggers: [ { kind: "detection", detections: ["person"], cameras: [$p] },
                         { kind: "detection", detections: ["person"], cameras: [$d] } ] },
  cooldownSeconds: 10,
  actions: [ { action: "webhook", url: $url } ] }')
anyr=$(hub POST /v1/automations "$rule" | jq -r .id)
sleep 4
person "$driveway"
run=$(wait_run "$anyr" 10)
say "Driveway: $( [ "$run" != null ] && echo "ran ($(jq -r .cause.cameraName <<< "$run"))" || echo "DIDN'T RUN" )"
person "$porch"
sleep 4
say "Porch 4 s later, within the cooldown: webhooks $(hooks /any) (expected 1)"
sleep 8
person "$porch"
sleep 4
say "Porch past the cooldown: webhooks $(hooks /any) (expected 2), last cause $(hub GET "/v1/automations/$anyr" | jq -r .lastRun.cause.cameraName)"

# ---- 4. share device ----------------------------------------------------------
say ""
say "## 4. A guest for 24 h, live view only"
until=$(date -u -d '+24 hours' +%Y-%m-%dT%H:%M:00.000Z)
invite=$(jq -cn --arg p "$porch" --arg until "$until" \
  '{role:"guest", scope:{all:false, cameras:[$p]}, guest:{until:$until}, expiresInMinutes:60, permissions:{live:true, history:false}}')
link=$(hub POST /v1/invites "$invite")
code=$(jq -r .uri <<< "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
paired=$(hub POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"Visitor (QA)\",\"platform\":\"android\"}")
guest=$(jq -r .token <<< "$paired")
gid=$(jq -r .deviceId <<< "$paired")
[ -n "$guest" ] && [ "$guest" != null ] || fail "the guest couldn't pair: $paired"
as_guest() { curl -ksS -o /dev/null -w '%{http_code}' -X "$1" "$API$2" -H "Authorization: Bearer $guest"; }
code_of() { curl -ksS -X "$1" "$API$2" -H "Authorization: Bearer $guest" | jq -r '.error.code // "ok"'; }
say "paired as $(jq -r .role <<< "$paired"); its own view: $(curl -ksS "$API/v1/devices/current" -H "Authorization: Bearer $guest" | jq -c '{role, guest, permissions}')"
say "live only: cameras $(as_guest GET /v1/cameras), snapshot $(as_guest GET "/v1/cameras/$porch/snapshot"), events $(as_guest GET /v1/events) $(code_of GET /v1/events), clips $(as_guest GET /v1/clips) $(code_of GET /v1/clips), Driveway $(as_guest GET "/v1/cameras/$driveway") (out of scope)"
say "the owner's list: $(hub GET /v1/devices | jq -c "[.devices[] | select(.id == \"$gid\") | {name, role, permissions, guest, lastSeenAt: (.lastSeenAt != null)}][0]")"
hub PATCH "/v1/devices/$gid" '{"permissions":{"live":false,"history":true}}' > "$OUT/device_history_only.json"
say "history only: snapshot $(as_guest GET "/v1/cameras/$porch/snapshot") $(code_of GET "/v1/cameras/$porch/snapshot"), events $(as_guest GET /v1/events)"
say "both off: $(hub PATCH "/v1/devices/$gid" '{"permissions":{"live":false,"history":false}}' | jq -r .error.code)"
hub DELETE "/v1/devices/$gid" > /dev/null
say "removed: cameras $(as_guest GET /v1/cameras) (expected 401)"
hub GET '/v1/audit?limit=8' | jq -c '[.entries[] | {action, subject, detail}]' > "$OUT/audit.json"

sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -E "automation|waits for the rest|held back|access changed|device removed" > "$OUT/hub_lines.log"
say ""
say "hub log lines with errors: $(sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -c ' ERROR ')"
exit 0
