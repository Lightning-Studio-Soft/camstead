#!/usr/bin/env bash
# cam.sh <host> <out file> <Cmd> [action] [param json]
# One login (CAM_USER, default admin, with CAM_PASS), one command, one
# logout: the camera's own HTTPS API.
# Run it under the shared camera lock (app/tool/lock.sh camera ...).
set -uo pipefail
HOST=$1 OUT=$2 CMD=$3 ACTION=${4:-0} PARAM=${5:-'{"channel":0}'}
PASS=${CAM_PASS-}
USER_NAME=${CAM_USER:-admin}
tok=$(curl -sk -m 15 -X POST "https://$HOST/api.cgi?cmd=Login" \
  -d "[{\"cmd\":\"Login\",\"param\":{\"User\":{\"Version\":\"0\",\"userName\":\"$USER_NAME\",\"password\":\"$PASS\"}}}]" |
  grep -o '"name" *: *"[^"]*"' | head -1 | sed 's/.*"\([^"]*\)"$/\1/')
if [ -z "$tok" ]; then echo "login failed" >&2; exit 1; fi
curl -sk -m 40 -X POST "https://$HOST/api.cgi?cmd=$CMD&token=$tok" \
  -d "[{\"cmd\":\"$CMD\",\"action\":$ACTION,\"param\":$PARAM}]" > "$OUT"
rc=$?
curl -sk -m 10 -X POST "https://$HOST/api.cgi?cmd=Logout&token=$tok" -d '[{"cmd":"Logout","param":{}}]' > /dev/null
exit $rc
