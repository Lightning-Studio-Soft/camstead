#!/bin/zsh
# The camera's own recording settings (GetRecV20), read straight from it,
# one request at a time: login, read, logout. As CAM_USER (default admin)
# with CAM_PASS (default empty: the factory login) from the environment,
# sent on curl's stdin. Prints a digest: enable, overwrite, pre/post record, and the
# hours on in each schedule table, plus a hash of the whole Rec object, so a
# before/after pair shows whether anything changed.
#   rec_state.sh <host>
set -u
HOST=${1:?pass the camera address}
api() { curl -ksS -m 15 -X POST "https://$HOST/api.cgi?$1" -H 'content-type: application/json' -d "$2"; }
login=$(jq -cn '[{cmd:"Login",param:{User:{Version:"0",userName:((env.CAM_USER // "") | if . == "" then "admin" else . end),password:(env.CAM_PASS // "")}}}]' |
  curl -ksS -m 15 -X POST "https://$HOST/api.cgi?cmd=Login" -H 'content-type: application/json' -d @-)
token=$(print -r -- "$login" | jq -r '.[0].value.Token.name // empty')
[[ -n $token ]] || { echo "login failed: $(print -r -- "$login" | jq -c '.[0].error // .' 2>/dev/null | head -c 200)"; exit 1; }
rec=$(api "cmd=GetRecV20&token=$token" '[{"cmd":"GetRecV20","action":0,"param":{"channel":0}}]')
api "cmd=Logout&token=$token" '[{"cmd":"Logout","param":{}}]' > /dev/null
print -r -- "$rec" | jq -c '.[0].value.Rec | {enable, overwrite, preRec, postRec, saveDay, hours: (.schedule.table | with_entries(.value |= (explode | map(select(. == 49)) | length)))}'
print -r -- "$rec" | jq -cS '.[0].value.Rec' | shasum -a 256 | cut -c1-16 | sed 's/^/rec sha256 /'
