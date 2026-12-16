#!/bin/zsh
# The camera's person detection sensitivity (GetAiAlarm people), read, or
# written back to <value> as a whole AiAlarm object (only `sensitivity`
# changed), then read again. One request at a time, as CAM_USER (default
# admin) with CAM_PASS (default empty: the factory login) from the
# environment, sent on curl's stdin. Run it under the camera lock.
#   CAM_USER=… CAM_PASS=… person_sens.sh <host> [value]
set -u
HOST=${1:?pass the camera address} WANT=${2:-}
api() { curl -ksS -m 40 -X POST "https://$HOST/api.cgi?$1" -H 'content-type: application/json' -d "$2"; }
token=$(jq -cn '[{cmd:"Login",param:{User:{Version:"0",userName:((env.CAM_USER // "") | if . == "" then "admin" else . end),password:(env.CAM_PASS // "")}}}]' |
  curl -ksS -m 40 -X POST "https://$HOST/api.cgi?cmd=Login" -H 'content-type: application/json' -d @- | jq -r '.[0].value.Token.name // empty')
[[ -n $token ]] || { echo "login failed"; exit 1; }
read_alarm() { api "cmd=GetAiAlarm&token=$token" '[{"cmd":"GetAiAlarm","action":0,"param":{"channel":0,"ai_type":"people"}}]' | jq -c '.[0].value.AiAlarm'; }
alarm=$(read_alarm)
echo "person sensitivity: $(print -r -- $alarm | jq .sensitivity)"
if [[ -n $WANT ]]; then
  body=$(print -r -- $alarm | jq -c --argjson v $WANT '[{"cmd":"SetAiAlarm","param":{"AiAlarm":(. + {sensitivity:$v})}}]')
  echo "SetAiAlarm: $(api "cmd=SetAiAlarm&token=$token" "$body" | jq -c '.[0] | {code, value, error}')"
  echo "read back: $(read_alarm | jq .sensitivity)"
fi
api "cmd=Logout&token=$token" '[{"cmd":"Logout","param":{}}]' > /dev/null
