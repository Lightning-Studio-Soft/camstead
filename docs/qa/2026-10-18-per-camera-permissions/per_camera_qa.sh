#!/usr/bin/env bash
# Per-camera permissions (ADR 0046) on a fresh hub with two test-pattern
# cameras (README here), from the repo root in `nix develop .#rust`:
#   docs/qa/2026-10-18-per-camera-permissions/per_camera_qa.sh <out dir>
#
# The cameras are mediamtx + ffmpeg test patterns added as `rtsp` cameras
# (Porch and Garden, 640x360 10 fps, keyframe 1 s). Detections are the hub
# console's simulated ones (`POST /dev/cameras/{id}/simulate/person`, the
# real event path). Live sessions are opened with a browser-like H.264
# offer (`offer.sdp`): the hub opens a viewer for it, which is what
# `watching` and the closing of sessions count (no video is played).
# 1. Mum, a viewer of Porch and Garden: both on the porch, history only on
#    the garden (the fixture's invite).
# 2. Sam, a member of every camera: live only on the garden. History,
#    clips and events camera by camera.
# 3. Sam watches both; the garden's live view goes off: its session alone
#    closes.
# 4. An older app's `permissions` alone: for every camera. A camera added
#    later follows the default. Removing a camera removes its entries.
# Ports: hub 19143 (UDP 19153, console 19183), RTSP 19154, RTP 19158/19159.
set -uo pipefail
OUT=${1:?out dir}
ROOT=$(git rev-parse --show-toplevel)
HERE=$ROOT/docs/qa/2026-10-18-per-camera-permissions
PRIV=$HERE/private/pattern
rm -rf "$PRIV"
mkdir -p "$PRIV/hub" "$OUT"
OUT=$(cd "$OUT" && pwd)
PORT=19143 UDP=19153 DEV=19183 RTSP=19154
# shellcheck source=../2026-10-17-automations/lib.sh
. "$ROOT/docs/qa/2026-10-17-automations/lib.sh"
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done; }
trap cleanup EXIT
: > "$OUT/qa.txt"
person() { # camera id: a person for 2 s
  dev POST "/dev/cameras/$1/simulate/person?seconds=2" > /dev/null
}
req() { # token method path [json]: the status and the error code
  local body
  body=$(curl -ksS -o "$PRIV/body" -w '%{http_code}' -X "$2" "$API$3" -H "Authorization: Bearer $1" \
    -H 'content-type: application/json' ${4:+-d "$4"})
  printf '%s %s' "$body" "$(jq -r '.error.code // empty' "$PRIV/body" 2>/dev/null)"
}
body() { # token method path [json]: the body
  curl -ksS -X "$2" "$API$3" -H "Authorization: Bearer $1" -H 'content-type: application/json' ${4:+-d "$4"}
}
offer=$(jq -Rs . < "$HERE/offer.sdp")
live() { # token camera: a live session's status (and error code)
  req "$1" POST "/v1/cameras/$2/live" "{\"stream\":\"sub\",\"sdp\":$offer}"
}
pair_invite() { # json name: "token id"
  local link code paired
  link=$(hub POST /v1/invites "$1")
  code=$(jq -r .uri <<< "$link" | sed -n 's/.*[?&]c=\([^&]*\).*/\1/p')
  [ -n "$code" ] || fail "no invite: $link"
  paired=$(hub POST /v1/pair "{\"code\":\"$code\",\"deviceName\":\"$2\",\"platform\":\"android\"}")
  printf '%s %s' "$(jq -r .token <<< "$paired")" "$(jq -r .deviceId <<< "$paired")"
}
watching() { # device id
  hub GET /v1/devices | jq -c "[.devices[] | select(.id == \"$1\") | .watching // []][0]"
}
cams() { # a list's camera ids, as names
  jq -r "[.[] | .cameraId] | unique | map(if . == \"$porch\" then \"Porch\" elif . == \"$garden\" then \"Garden\" elif . == \"${shed:-}\" then \"Shed\" else . end) | join(\", \")"
}

printf 'logLevel: warn\nrtspAddress: :%s\nrtpAddress: :19158\nrtcpAddress: :19159\nrtmp: no\nhls: no\nwebrtc: no\nsrt: no\nmoq: no\npaths:\n  all_others:\n' "$RTSP" > "$PRIV/mediamtx.yml"
(cd "$PRIV" && exec nix shell nixpkgs#mediamtx -c mediamtx mediamtx.yml) > "$PRIV/mediamtx.log" 2>&1 &
pids+=($!)
sleep 3
for path in porch garden shed; do
  ffmpeg -nostdin -loglevel error -re -f lavfi -i "testsrc2=size=640x360:rate=10" -c:v libx264 -preset ultrafast \
    -tune zerolatency -b:v 400k -g 10 -keyint_min 10 -sc_threshold 0 -pix_fmt yuv420p \
    -f rtsp "rtsp://127.0.0.1:$RTSP/$path" > "$PRIV/ffmpeg-$path.log" 2>&1 &
  pids+=($!)
done
sleep 2

start_hub
add() { # name path
  hub POST /v1/cameras "{\"brand\":\"rtsp\",\"host\":\"\",\"username\":\"qa\",\"password\":\"test-pattern\",\"name\":\"$1\",\"mainUrl\":\"rtsp://127.0.0.1:$RTSP/$2\",\"subUrl\":\"rtsp://127.0.0.1:$RTSP/$2\"}" | jq -r .id
}
porch=$(add Porch porch)
garden=$(add Garden garden)
[ -n "$porch" ] && [ "$garden" != null ] || fail "no cameras"
wait_online "$porch"
wait_online "$garden"
say "cameras: Porch $porch, Garden $garden (640x360 10 fps test patterns)"
person "$porch"
person "$garden"
sleep 9 # the events end and their clips close

# ---- 1. Mum: both on the porch, history only on the garden -------------------
say ""
say "## 1. Mum, a viewer of Porch and Garden: both on the porch, history only on the garden"
invite=$(sed -e "s/0192a8f0-0000-7000-8000-0000000000c1/$porch/g" -e "s/0192a8f0-0000-7000-8000-0000000000c2/$garden/g" \
  "$ROOT/contracts/fixtures/hub/invite_request_camera_permissions.json")
read -r mum mum_id <<< "$(pair_invite "$invite" "Mum (QA)")"
[ -n "$mum" ] && [ "$mum" != null ] || fail "Mum couldn't pair"
body "$mum" GET /v1/devices/current | jq . > "$OUT/mum_current.json"
say "her own view: $(jq -c '{role, permissions, cameraPermissions: (.cameraPermissions | with_entries(.key |= if . == "'"$garden"'" then "Garden" else . end))}' "$OUT/mum_current.json")"
say "live: Porch $(live "$mum" "$porch"), Garden $(live "$mum" "$garden")"
say "the picture now: Porch $(req "$mum" GET "/v1/cameras/$porch/snapshot") (an RTSP camera has none), Garden $(req "$mum" GET "/v1/cameras/$garden/snapshot")"
say "events: $(body "$mum" GET /v1/events | jq '.events' | cams); clips: $(body "$mum" GET /v1/clips | jq '.clips' | cams)"
say "watching: $(watching "$mum_id" | jq -c "map(if . == \"$porch\" then \"Porch\" else . end)")"

# ---- 2. Sam: live only on the garden ----------------------------------------
say ""
say "## 2. Sam, a member of every camera: live only on the garden"
read -r sam sam_id <<< "$(pair_invite "{\"role\":\"member\",\"cameraPermissions\":{\"$garden\":{\"live\":true,\"history\":false}}}" "Sam (QA)")"
[ -n "$sam" ] && [ "$sam" != null ] || fail "Sam couldn't pair"
say "events: $(body "$sam" GET /v1/events | jq '.events' | cams) (the owner: $(hub GET /v1/events | jq '.events' | cams))"
say "clips: $(body "$sam" GET /v1/clips | jq '.clips' | cams)"
say "the garden's events: $(req "$sam" GET "/v1/events?cameraId=$garden"); the porch's: $(req "$sam" GET "/v1/events?cameraId=$porch")"
g_event=$(hub GET "/v1/events?cameraId=$garden" | jq -r '.events[0].id')
p_event=$(hub GET "/v1/events?cameraId=$porch" | jq -r '.events[0].id')
g_clip=$(hub GET "/v1/clips?cameraId=$garden" | jq -r '.clips[0].id')
p_clip=$(hub GET "/v1/clips?cameraId=$porch" | jq -r '.clips[0].id')
say "an event's picture: Garden $(req "$sam" GET "/v1/events/$g_event/snapshot"), Porch $(req "$sam" GET "/v1/events/$p_event/snapshot")"
say "a clip's video: Garden $(req "$sam" GET "/v1/clips/$g_clip"), Porch $(req "$sam" GET "/v1/clips/$p_clip")"
say "the timeline: Garden $(req "$sam" GET "/v1/cameras/$garden/timeline?date=$(date +%F)"), Porch $(req "$sam" GET "/v1/cameras/$porch/timeline?date=$(date +%F)")"
say "a manual recording on the garden: $(req "$sam" POST "/v1/cameras/$garden/recording" '{"stream":"sub"}')"

# ---- 3. the garden's live view off closes its session only ------------------
say ""
say "## 3. Sam watches both; the garden's live view goes off"
say "live: Porch $(live "$sam" "$porch"), Garden $(live "$sam" "$garden"); watching $(watching "$sam_id" | jq -c "map(if . == \"$porch\" then \"Porch\" elif . == \"$garden\" then \"Garden\" else . end)")"
t0=$(ms)
patched=$(hub PATCH "/v1/devices/$sam_id" "{\"cameraPermissions\":{\"$garden\":{\"live\":false,\"history\":true}}}")
t1=$(ms)
printf '%s\n' "$patched" | jq . > "$OUT/sam_patched.json"
say "PATCH answered in $((t1 - t0)) ms; watching then: $(watching "$sam_id" | jq -c "map(if . == \"$porch\" then \"Porch\" elif . == \"$garden\" then \"Garden\" else . end)")"
say "live again: Garden $(live "$sam" "$garden"); the garden's events now: $(req "$sam" GET "/v1/events?cameraId=$garden")"

# ---- 4. older apps, a camera added later, a camera removed ------------------
say ""
say "## 4. An older app's patch, a camera added later, a camera removed"
hub PATCH "/v1/devices/$sam_id" '{"permissions":{"live":true,"history":false}}' | jq . > "$OUT/sam_older_app.json"
say "\`permissions\` alone: $(jq -c '{permissions, cameraPermissions}' "$OUT/sam_older_app.json") (every camera live only)"
shed=$(add Shed shed)
wait_online "$shed"
person "$shed"
sleep 4
say "Shed, added later: live $(live "$sam" "$shed"), its events $(req "$sam" GET "/v1/events?cameraId=$shed") (the default: live only)"
hub DELETE "/v1/cameras/$garden" > /dev/null
say "Garden removed: Mum's entries $(hub GET /v1/devices | jq -c "[.devices[] | select(.id == \"$mum_id\") | .cameraPermissions // {}][0]")"
hub GET '/v1/audit?limit=12' | jq -c '[.entries[] | {action, subject, detail}]' > "$OUT/audit.json"

sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -E "access changed|live session closed|device paired" > "$OUT/hub_lines.log"
say ""
say "hub log lines with errors: $(sed 's/\x1b\[[0-9;]*m//g' "$PRIV/hub.log" | grep -c ' ERROR ')"
exit 0
