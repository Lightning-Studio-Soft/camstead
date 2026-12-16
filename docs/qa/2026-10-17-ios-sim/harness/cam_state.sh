#!/bin/zsh
# The camera's settings that these journeys could touch, read straight
# from it, one request at a time (login, each read, logout), as CAM_USER
# (default admin) with CAM_PASS (default empty: a reset camera's factory
# login), both from the environment; the login goes on curl's stdin, never
# a command line. Run it under the camera lock.
#   CAM_USER=… CAM_PASS=… cam_state.sh <out.json> <host>
# Writes every command's `value` (no ranges) into one sorted JSON, with
# the clock's moving fields left out, so two reads diff cleanly:
#   diff <(jq -S . before.json) <(jq -S . after.json)
set -u
OUT=$1 HOST=${2:?pass the camera address}
api() { curl -ksS -m 20 -X POST "https://$HOST/api.cgi?$1" -H 'content-type: application/json' -d "$2"; }
login=$(jq -cn '[{cmd:"Login",param:{User:{Version:"0",userName:((env.CAM_USER // "") | if . == "" then "admin" else . end),password:(env.CAM_PASS // "")}}}]' |
  curl -ksS -m 20 -X POST "https://$HOST/api.cgi?cmd=Login" -H 'content-type: application/json' -d @-)
token=$(print -r -- "$login" | jq -r '.[0].value.Token.name // empty')
[[ -n $token ]] || { echo "login failed: $(print -r -- "$login" | head -c 200)"; exit 1; }
ch='{"channel":0}'
cmds=(
  "GetMdAlarm|$ch" "GetAiCfg|$ch"
  'GetAiAlarm|{"channel":0,"ai_type":"people"}' 'GetAiAlarm|{"channel":0,"ai_type":"dog_cat"}'
  "GetMask|$ch" "GetPtzPreset|$ch" "GetPtzGuard|$ch" "GetPtzPatrol|$ch"
  "GetAudioAlarmV20|$ch" "GetAudioCfg|$ch" "GetWhiteLed|$ch" "GetRecV20|$ch"
  "GetEmailV20|$ch" "GetFtpV20|$ch" "GetEnc|$ch" "GetIsp|$ch" "GetOsd|$ch"
  "GetIrLights|$ch" "GetPowerLed|$ch" "GetWebHook|$ch" "GetPushV20|$ch"
  'GetUser|{}' 'GetTime|{}' 'GetNtp|{}' 'GetLocalLink|{}' 'GetNetPort|{}'
  'GetUpnp|{}' 'GetP2p|{}' 'GetAutoMaint|{}'
  'GetPtzCurPos|{"PtzCurPos":{"channel":0}}'
)
tmp=$(mktemp -d)
i=0
for c in $cmds; do
  name=${c%%|*} param=${c#*|}
  key=$name
  [[ $name == GetAiAlarm ]] && key="GetAiAlarm.$(print -r -- $param | jq -r .ai_type)"
  reply=$(api "cmd=$name&token=$token" "[{\"cmd\":\"$name\",\"action\":0,\"param\":$param}]")
  print -r -- "$reply" | jq -c --arg k "$key" '{($k): (.[0].value // {error: .[0].error})}' > "$tmp/$(printf %02d $i).json" 2>/dev/null \
    || print -r -- "{\"$key\":{\"unreadable\":true}}" > "$tmp/$(printf %02d $i).json"
  i=$((i + 1))
done
api "cmd=Logout&token=$token" '[{"cmd":"Logout","param":{}}]' > /dev/null
# The clock moves between reads: keep its zone and formats, not its time.
jq -s -S 'add | if .GetTime.Time then .GetTime.Time |= del(.year, .mon, .day, .hour, .min, .sec) else . end' "$tmp"/*.json > "$OUT"
rm -rf "$tmp"
jq -r '"position: \(.GetPtzCurPos.PtzCurPos // .GetPtzCurPos)"' "$OUT"
jq -cS . "$OUT" | shasum -a 256 | cut -c1-16 | sed 's/^/state sha256 /'
