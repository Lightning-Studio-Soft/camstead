#!/usr/bin/env bash
# Privacy mode journey against the dev hub and the test camera.
# Prints status codes, timings and states only; image bodies are discarded.
# Needs the hub running with --dev-http 127.0.0.1:8181 and its log in HUB_LOG
# (RUST_LOG=info,camstead_reolink=debug shows the camera's privacy pushes),
# and a paired QA device's token in TOKEN_FILE. Ends with privacy off.
#   HUB=https://<lan-ip>:8443 HUB_LOG=hub.log TOKEN_FILE=qa-token ./privacy_qa.sh
set -uo pipefail
S=${TMPDIR:-/tmp}
T=$(cat "${TOKEN_FILE:?}")
H=${HUB:?}
LOG=${HUB_LOG:?}
JQ="nix run nixpkgs#jq --"

api() { # method path [json] -> "<code> <seconds>" ; body in $S/body
  local m=$1 p=$2 d=${3:-}
  if [ -n "$d" ]; then
    curl -sk -o "$S/body" -w '%{http_code} %{time_total}' -X "$m" -H "authorization: Bearer $T" -H 'content-type: application/json' -d "$d" "$H$p"
  else
    curl -sk -o "$S/body" -w '%{http_code} %{time_total}' -X "$m" -H "authorization: Bearer $T" "$H$p"
  fi
}
status() { curl -s 127.0.0.1:8181/dev/cameras | $JQ -r '.cameras[0].status'; }
mark() { wc -l < "$LOG"; }
since() { tail -n +"$1" "$LOG" | sed 's/\x1b\[[0-9;]*m//g'; }

for _ in $(seq 1 40); do [ "$(status)" = online ] && break; sleep 0.5; done
ID=$(curl -s 127.0.0.1:8181/dev/cameras | $JQ -r '.cameras[0].id')
echo "1. camera status: $(status); privacy capability: $(curl -s 127.0.0.1:8181/dev/cameras | $JQ -r '.cameras[0].capabilities.privacy')"
echo "2. snapshot (sub) before: $(api GET "/v1/cameras/$ID/snapshot") ($(stat -c %s "$S/body") bytes, discarded)"; rm -f "$S/body"

M=$(mark)
echo "3. PUT privacy on: $(api PUT "/v1/cameras/$ID/privacy" '{"on":true}') -> status $($JQ -r .status "$S/body")"
echo "4. snapshot while private: $(api GET "/v1/cameras/$ID/snapshot") $($JQ -c .error "$S/body")"
echo "5. live while private: $(api POST "/v1/cameras/$ID/live" '{"stream":"sub","sdp":"v=0"}') $($JQ -c .error "$S/body")"
echo "6. manual recording while private: $(api POST "/v1/cameras/$ID/recording" '{"stream":"sub"}') $($JQ -c .error "$S/body")"
sleep 12
echo "7. dev page status after 12 s: $(status)"
echo "   hub log since privacy on:"
since "$M" | grep -E 'privacy|streaming|rtsp:|status|viewer' | cut -c1-200 | sed 's/^/     /'

M=$(mark)
echo "8. PUT privacy off: $(api PUT "/v1/cameras/$ID/privacy" '{"on":false}') -> status $($JQ -r .status "$S/body")"
for i in $(seq 1 40); do since "$M" | grep -q 'streaming' && break; sleep 0.5; done
echo "9. sub stream after privacy off: $(since "$M" | grep -c 'streaming') 'streaming' line(s) within $((i / 2)) s"
echo "10. snapshot after: $(api GET "/v1/cameras/$ID/snapshot") ($(stat -c %s "$S/body") bytes, discarded)"; rm -f "$S/body"
echo "    hub log since privacy off:"
since "$M" | grep -E 'privacy|streaming|status' | cut -c1-200 | sed 's/^/     /'
echo "11. final status: $(status)"
