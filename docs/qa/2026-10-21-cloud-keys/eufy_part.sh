# Part 7 of cloud_keys_qa.sh (sourced): eufy, against camstead-eufy's
# `fake_eufy` (a camera on its own at $ESTATION, H.265 and AAC, eufy's
# P2P on $EP2P). Uses the main script's helpers.
EPASS=fake-eufy-password-1
ebody() { # extra-json
  jq -cn --arg h "$ESTATION" --arg p "$EPASS" --argjson x "$1" \
    '{preset:"eufy-p2p",host:$h,username:"qa.owner@example.com",password:$p,name:"QA eufy",country:"US"} + $x'
}
estats() { curl -sS "http://$ECLOUD/_qa/stats"; }

# The fake counts its own stats requests too: one more is this check's.
before=$(estats | jq -c '{requests, logins}')
r=$(ebody '{}' | add)
after=$(estats | jq -c '{requests, logins}')
say "eufy without the opt-in: $(jq -c .error.code <<< "$r"); the fake eufy cloud's counts: $before before, $after after (one request is the count itself)"
[ "$(jq -r .error.code <<< "$r")" = maker_cloud_off ] &&
  [ "$(jq .requests <<< "$after")" = "$(($(jq .requests <<< "$before") + 1))" ] &&
  [ "$(jq .logins <<< "$after")" = "$(jq .logins <<< "$before")" ]
check $? "eufy: refused without the opt-in, nothing sent"

start=$(ms)
r=$(ebody '{"makerCloud":true}' | add)
cam=$(jq -r .id <<< "$r")
say "eufy with the opt-in: added in $(($(ms) - start)) ms as $(jq -c '{brand, model, streams: [.streams[] | {id, codec, width, height}]}' <<< "$r")"
[ -n "$cam" ] && [ "$cam" != null ]
check $? "eufy: added with the opt-in"
t=$(wait_status "$cam" online 30)
c=$(hub GET "/v1/cameras/$cam")
say "eufy online after ${t:-never} ms: $(jq -c '{status, audio: .capabilities.audio, battery: .capabilities.battery}' <<< "$c")"
[ "$(jq -r .status <<< "$c")" = online ]
check $? "eufy: online from its video"
for stream in $(jq -r '.streams[].id' <<< "$c"); do
  play eufy "$stream" "${LIVE_SECS:-15}"
done

curl -sS -X POST "http://$ECLOUD/_qa/outage?on=1" > /dev/null
start=$(ms)
r=$(jq -cn --arg p "$EPASS" '{preset:"eufy-p2p",host:"127.0.0.9",username:"qa.other@example.com",password:$p,makerCloud:true}' | add)
took=$(($(ms) - start))
say "eufy adding while its cloud is down: $(jq -c .error.code <<< "$r") in $took ms"
[ "$(jq -r .error.code <<< "$r")" = maker_cloud_down ] && [ "$took" -lt 20000 ]
check $? "eufy: adding answers maker_cloud_down within 20 s"
curl -sS -X POST "http://$ECLOUD/_qa/outage?on=0" > /dev/null
hub DELETE "/v1/cameras/$cam" > /dev/null
