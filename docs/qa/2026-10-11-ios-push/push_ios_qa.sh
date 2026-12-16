#!/bin/zsh -l
# iOS push end to end, on the Mac (README here):
#  - a dedicated QA hub (push_probe only sends for devices named "Push QA"),
#    its data in private/push-hub;
#  - with a cloud URL (the dev stack's ApiUrl, or your own helper), its
#    push relay: FCM, then APNs. With `apns`, the same payload FCM would
#    deliver (push_probe --apns-payload) goes straight to Apple's sandbox
#    with the APNs key (APNS_KEY), skipping FCM. (`simctl push`
#    can't stand in: it never runs the notification extension.)
#  - the app on an Apple silicon Simulator (integration_test/push_ios_test.dart).
# The probe sends a synthetic "Person · Test camera" event with the app
# open, then with it in the background, where a UI test (allow/) taps the
# alert and the journey checks that its event opens. The frames show both
# alerts.
#   [APNS_KEY=<…/AuthKey_<id>.p8>] docs/qa/2026-10-11-ios-push/push_ios_qa.sh <simulator udid> <out dir> <cloud URL | apns>
# APNS_KEY is needed with `apns` only; the key's id comes from its file name.
# PICTURES=<helper URL> (with apns): the alerts name a picture (ADR 0019), a
# demo illustration the probe seals and leaves at that helper (the dev
# stack's ApiUrl), where the hub registers; the extension adds it.
set -uo pipefail
DEVICE=${1:?simulator udid}
OUT=${2:?output dir}
CLOUD=${3:?cloud URL or apns}
ROOT=${ROOT:-~/dev/camstead}
QA=$ROOT/docs/qa/2026-10-11-ios-push
if [ "$CLOUD" = apns ]; then
  : "${APNS_KEY:?set APNS_KEY to the path of your AuthKey_<id>.p8 (needed with apns)}"
  APNS_KEY_ID=${${APNS_KEY:t:r}#AuthKey_}
fi
DATA=$QA/private/push-hub
FLUTTER=~/fvm/versions/3.47.5/bin/flutter
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer LANG=en_US.UTF-8
mkdir -p "$OUT" "$DATA"
: > "$OUT/probe.log"

cd $ROOT/hub || exit 1
cargo build -q -p camstead-hub --bin camstead-hub --example push_probe || exit 1
HUB=$ROOT/hub/target/debug/camstead-hub
PROBE=$ROOT/hub/target/debug/examples/push_probe
$HUB --data-dir "$DATA" unpair --all >/dev/null
PICTURES=${PICTURES:-}
if [ "$CLOUD" != apns ]; then REACH=(--cloud-url "$CLOUD")
elif [ -n "$PICTURES" ]; then REACH=(--cloud-url "$PICTURES")
else REACH=(--no-cloud); fi
$HUB --data-dir "$DATA" --port 8446 --udp-port 8556 "${REACH[@]}" run > "$OUT/hub.log" 2>&1 &
hub=$!
trap 'kill $hub $test $allow $opener 2>/dev/null' EXIT
test=
allow=
opener=
PAIR=
for i in {1..120}; do
  PAIR=$(grep -o 'camstead://pair?[^ ]*' "$OUT/hub.log" | tail -1)
  [ -n "$PAIR" ] && break
  sleep 0.5
done
[ -n "$PAIR" ] || { echo "the hub printed no pairing link"; tail -20 "$OUT/hub.log"; exit 1; }

# iOS asks before showing notifications, and a Flutter test can't tap the
# prompt: a small UI test (allow/) waits for it and taps Allow.
ALLOW=$OUT/allow
rm -rf "$ALLOW"; mkdir -p "$ALLOW"
GEM_HOME=$(echo /opt/homebrew/Cellar/cocoapods/*/libexec(N[-1])) /opt/homebrew/opt/ruby/bin/ruby \
  $QA/allow/make_project.rb "$ALLOW" >/dev/null || exit 1
xcodebuild build-for-testing -project "$ALLOW/Allow.xcodeproj" -scheme AllowUITests \
  -destination id="$DEVICE" -derivedDataPath "$ALLOW/dd" > "$ALLOW/build.log" 2>&1 || { echo "allow: build failed"; exit 1; }
XCTESTRUN=$(echo $ALLOW/dd/Build/Products/*.xctestrun)
ui() {
  xcodebuild test-without-building -xctestrun "$XCTESTRUN" -destination id="$DEVICE" \
    -only-testing:AllowUITests/AllowNotifications/$1
}
ui testAllow > "$OUT/allow.log" 2>&1 &
allow=$!

cd $ROOT/app || exit 1
PICTURE=()
if [ -n "$PICTURES" ]; then
  # The picture: a demo illustration, as a JPEG.
  sips -s format jpeg -z 512 896 "$ROOT/app/assets/demo/yard_person.png" --out "$OUT/demo.jpg" >/dev/null || exit 1
  PICTURE=(--picture "$OUT/demo.jpg" "$PICTURES")
fi
$FLUTTER test integration_test/push_ios_test.dart -d "$DEVICE" \
  --dart-define-from-file=env/push-ios-qa.json --dart-define=PAIR_URI="$PAIR" \
  --dart-define=PICTURES=$([ -n "$PICTURES" ] && echo true || echo false) \
  > "$OUT/test.log" 2>&1 &
test=$!

marker() {
  until grep -q "CAMSTEAD_RESULT $1" "$OUT/test.log"; do
    kill -0 $test 2>/dev/null || { echo "the journey ended before $1"; return 1; }
    sleep 1
  done
}
probe() {
  if [ "$CLOUD" != apns ]; then
    $PROBE "$DATA" "$CLOUD" >> "$OUT/probe.log" 2>&1 || echo "probe failed (probe.log)"
  else
    # The journey left the phone's APNs token in its container (never a log).
    token=$(xcrun simctl get_app_container "$DEVICE" com.mycamstead.app data)/Documents/push_qa_apns_token
    $PROBE "$DATA" --apns-payload "$OUT/apns.json" "${PICTURE[@]}" >> "$OUT/probe.log" 2>&1 &&
      swift "$QA/apns_send.swift" "$APNS_KEY" "$APNS_KEY_ID" 365XF65394 "$token" "$OUT/apns.json" \
        >> "$OUT/probe.log" 2>&1 ||
      echo "probe failed (probe.log)"
    rm -f "$OUT/apns.json"
  fi
}

if marker PUSH_QA_READY; then
  sleep 2; probe; sleep 4
  xcrun simctl io "$DEVICE" screenshot "$OUT/01_foreground.png" >/dev/null 2>&1
fi
if marker PUSH_QA_BACKGROUND; then
  xcrun simctl launch "$DEVICE" com.apple.Preferences >/dev/null
  # With pictures, the UI test first presses the alert open (its picture).
  ui "$([ -n "$PICTURES" ] && echo testExpandThenOpen || echo testOpenAlert)" > "$OUT/open.log" 2>&1 &
  opener=$!
  sleep 10; probe; sleep 2
  xcrun simctl io "$DEVICE" screenshot "$OUT/02_background.png" >/dev/null 2>&1
  if [ -n "$PICTURES" ]; then
    for i in {1..30}; do grep -q ALERT_EXPANDED "$OUT/open.log" && break; sleep 1; done
    sleep 2
    xcrun simctl io "$DEVICE" screenshot "$OUT/02b_picture.png" >/dev/null 2>&1
  fi
  # The UI test taps the alert, which opens the app on the event.
  wait $opener || { echo "the alert wasn't tapped (open.log)"; xcrun simctl launch "$DEVICE" com.mycamstead.app >/dev/null; }
  sleep 3
  xcrun simctl io "$DEVICE" screenshot "$OUT/03_opened.png" >/dev/null 2>&1
fi
wait $test
code=$?
grep -hoE 'ALLOW_TAPPED|NO_PROMPT' "$OUT/allow.log" | head -1
grep -hE 'ALERT_(SEEN|EXPANDED|TAPPED)' "$OUT/open.log" 2>/dev/null
grep -E 'CAMSTEAD_RESULT|All tests passed|Some tests failed|EXCEPTION' "$OUT/test.log"
cat "$OUT/probe.log"
echo "journey exit=$code"
exit $code
