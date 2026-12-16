#!/usr/bin/env bash
# Two phones, one household, real geofences: runs
# app/integration_test/household_phone_test.dart on two emulators against a
# hub, plays the owner from the host, moves each phone in and out of home
# with `adb emu geo fix`, and checks the hub's mode after every move.
#
#   cd app && nix develop .. -c ../docs/qa/2026-10-09-household/household_qa.sh \
#     ../hub/target/debug/camstead-hub <fresh data dir> emulator-5584 emulator-5586
#
# The hub must already run on that data dir with --port 18445. The places
# are public: Praça do Comércio, Lisbon, and a point about 1.5 km north.
set -u
hub_bin=$1 data=$2 dev_a=$3 dev_b=$4
logs=${LOGS:-$(mktemp -d)}
port=18445
api="https://127.0.0.1:$port"
home="-9.1364 38.7075" # adb order: longitude latitude
away="-9.1390 38.7210"

say() { printf '%s %s\n' "$(date +%T)" "$*"; }
code() { "$hub_bin" --data-dir "$data" --port $port pair 2>/dev/null | grep -o 'camstead://pair?[^ ]*' | head -1; }

# The owner, from the host: the first device to pair.
owner_code=$(code | grep -o 'c=[A-Za-z0-9_-]*' | cut -c3-)
owner=$(curl -sk "$api/v1/pair" -H 'content-type: application/json' \
  -d "{\"code\":\"$owner_code\",\"deviceName\":\"Owner (host)\",\"platform\":\"android\"}" |
  grep -o '"token":"[^"]*"' | cut -d'"' -f4)
[ -n "$owner" ] || { echo "owner pairing failed"; exit 1; }
api_put() { curl -sk -X PUT "$api$1" -H "authorization: Bearer $owner" -H 'content-type: application/json' --data "$2" -o /dev/null -w '%{http_code}'; }
mode() { curl -sk "$api/v1/mode" -H "authorization: Bearer $owner"; }
# Each phone's link: a member who sees every camera, from the owner (a
# console code pairs only the hub's first device).
invite() { curl -sk -X POST "$api/v1/pairing-codes" -H "authorization: Bearer $owner" | grep -o 'camstead://pair?[^"]*'; }
[ "$(api_put /v1/mode/automation '{"presence":true,"schedule":[],"timeZone":"UTC"}')" = 200 ] || { echo "automation refused"; exit 1; }
say "owner paired; household rule on"

# Each phone keeps getting fixes for its target place (and its grants).
target() { cat "$logs/target-$1"; }
feed() {
  local dev=$1 log=$2
  while [ ! -e "$logs/stop" ]; do
    if grep -q 'CAMSTEAD_STEP grant' "$log" 2>/dev/null && [ ! -e "$logs/granted-$dev" ]; then
      adb -s "$dev" shell pm grant com.mycamstead.app android.permission.ACCESS_FINE_LOCATION || true
      adb -s "$dev" shell pm grant com.mycamstead.app android.permission.ACCESS_BACKGROUND_LOCATION || true
      touch "$logs/granted-$dev"
    fi
    adb -s "$dev" emu geo fix $(target "$dev") >/dev/null 2>&1
    sleep 3
  done
}

run_phone() {
  local dev=$1 name=$2 file="env/household-$3.json"
  printf '{\n  "CAMSTEAD_ENV": "e2e",\n  "DEV_MENU": true,\n  "DEMO_LIVE_EVENTS": false,\n  "PAIR_URI": "%s",\n  "HUB_HOST": "10.0.2.2",\n  "PHONE_NAME": "%s"\n}\n' "$(invite)" "$name" >"$file"
  echo "$home" >"$logs/target-$dev"
  feed "$dev" "$logs/$3.log" &
  (fvm flutter test integration_test/household_phone_test.dart -d "$dev" \
    --dart-define-from-file="$file" >"$logs/$3.log" 2>&1; echo "EXIT $?" >>"$logs/$3.log") &
}

wait_for() { # <seconds> <description> <command…>
  local limit=$1 what=$2 start=$SECONDS
  shift 2
  until "$@"; do
    if ((SECONDS - start > limit)); then say "FAIL: $what (after $limit s): $(mode)"; return 1; fi
    sleep 2
  done
  say "OK: $what after $((SECONDS - start)) s: $(mode)"
}
ready() { grep -q 'CAMSTEAD_STEP ready' "$logs/$1.log"; }
mode_is() { mode | grep -q "\"mode\":\"$1\"" && { [ -z "${2:-}" ] || mode | grep -q "\"changedBy\":\"$2\""; }; }

# Phone A starts first, B once A is running (one Flutter build at a time).
run_phone "$dev_a" "Phone A" a
wait_for 600 "Phone A at home, sharing" ready a || exit 1
run_phone "$dev_b" "Phone B" b
wait_for 600 "Phone B at home, sharing" ready b || exit 1
mode_is home && say "both home: Home"

failed=0
echo "$away" >"$logs/target-$dev_a"
say "Phone A leaves"
sleep 30
if mode_is home; then say "OK: Phone B is still home, the hub stays Home: $(mode)"; else say "FAIL: $(mode)"; failed=1; fi

echo "$away" >"$logs/target-$dev_b"
say "Phone B leaves"
wait_for 240 "everyone left: Away" mode_is away "Everyone left" || failed=1

echo "$home" >"$logs/target-$dev_a"
say "Phone A comes home"
wait_for 240 "Phone A is home: Home" mode_is home "Phone A is home" || failed=1

say "owner turns the household rule off; phones unpair"
api_put /v1/mode/automation '{"presence":false,"schedule":[],"timeZone":"UTC"}' >/dev/null
for p in a b; do
  for _ in $(seq 1 60); do grep -q '^EXIT' "$logs/$p.log" && break; sleep 2; done
  say "phone $p: $(grep -E 'All tests passed|Some tests failed|^EXIT' "$logs/$p.log" | tr '\n' ' ')"
done
touch "$logs/stop"
wait
curl -sk "$api/v1/audit?limit=10" -H "authorization: Bearer $owner" |
  grep -o '"actor":"[^"]*","deviceId":[^,]*,"action":"mode","subject":null,"subjectId":null,"detail":"[a-z]*"' |
  sed 's/"deviceId":"[^"]*"/"deviceId":"…"/'
exit $failed
