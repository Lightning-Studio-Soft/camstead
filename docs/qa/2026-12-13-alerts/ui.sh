#!/bin/zsh -l
# One of AlertsUI's tests on the Simulator (README.md), on the Mac, from the
# folder that holds qa/ui (built with build-for-testing):
#   ui.sh <test> [NAME=value ...]    e.g. ui.sh testAlert ALERT=saw PRESS="Snooze 1 hour" SHOT=/tmp/x
# Prints the test's markers (ALERT_SEEN, ACTION_TAPPED, SEEN, ...) and its result.
export DEVELOPER_DIR=/Applications/Xcode-27.1.app/Contents/Developer
cd ~/camstead-qa/qa || exit 1
test=$1; shift
for kv in "$@"; do export "TEST_RUNNER_$kv"; done
xcodebuild test-without-building -xctestrun $(echo ui/dd/Build/Products/*.xctestrun) \
  -destination id=$(cat sim.udid) -only-testing:AlertsUITests/AlertsUI/$test > ui/$test.log 2>&1
code=$?
grep -hE '^(SETTINGS_[A-Z]*|LINK_LABEL|ALLOW_TAPPED|NO_PROMPT|ALERT_SEEN|APP_STATE|ACTIONS_SHOWN|ACTION_TAPPED|TAP_EPOCH|SNOOZE_SAID|TAPPED_SAID|CENTER|SEEN|TAPPED|ALERT_TAPPED|SETTINGS_APP_OPEN)|error:' ui/$test.log | head -20
echo "$test exit=$code"
exit $code
