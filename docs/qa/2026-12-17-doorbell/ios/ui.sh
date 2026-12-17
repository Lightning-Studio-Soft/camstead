#!/bin/zsh -l
# One UI test on the Simulator, on the Mac, from the folder holding sim.udid and
# ui/ (README.md, "Rerun (iOS)"):
#   ui.sh <Class>/<test> [NAME=value ...]   e.g. ui.sh AlertsUI/testTapSystem BUTTON=Open
#   ui.sh shot <name>                       saves shots/<name>.png
export DEVELOPER_DIR=/Applications/Xcode-27.1.app/Contents/Developer
S=$(cat sim.udid)
if [ "$1" = shot ]; then mkdir -p shots; xcrun simctl io $S screenshot shots/$2.png > /dev/null 2>&1; echo shots/$2.png; exit 0; fi
test=$1; shift
for kv in "$@"; do export "TEST_RUNNER_$kv"; done
xcodebuild test-without-building -xctestrun $(echo ui/dd/Build/Products/*.xctestrun) \
  -destination id=$S -only-testing:DoorbellUITests/$test > ui/last.log 2>&1
code=$?
grep -hE '^([A-Z_]+ |TAPPED|error:)|failed -' ui/last.log | head -12
echo "$test exit=$code"
