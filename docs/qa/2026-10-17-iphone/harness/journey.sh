#!/bin/zsh
# One journey on a real iPhone with the Allow helper beside it:
#   journey.sh <name> <integration_test/…dart> [flutter test args…]
# The helper (allow/, a UI test with no app of its own) taps "Allow" on the
# Local Network and notification prompts, which come back with every fresh
# install. A connection made while the prompt is up fails, so first a
# warm-up (lan_warmup_test.dart, --no-uninstall) gets the permission; the
# journey's own install then updates that app and keeps it. Its storage is
# untouched (no app launch). NO_ALLOW=1 skips the helper, NO_WARMUP=1 the
# warm-up. Logs: <name>.log (this), <name>.allow.log; exit code: <name>.exit.
set -u
name=$1
P=$HOME/dev/camstead/docs/qa/2026-10-17-iphone/private
UDID=${UDID:?the iPhone UDID, from xcrun devicectl list devices}
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
# A fresh app: what an earlier run left (an install it didn't remove) goes.
xcrun devicectl device uninstall app --device $UDID com.mycamstead.app > /dev/null 2>&1
allow=
if [[ -z ${NO_ALLOW:-} ]]; then
  # A helper left from an earlier start would watch too: one at a time.
  pkill -f "xcodebuild test-without-building -xctestrun $P/allow" 2>/dev/null
  XCTESTRUN=$(print -r -- $P/allow/dd/Build/Products/*.xctestrun)
  TEST_RUNNER_LOOP_SECONDS=${ALLOW_SECONDS:-1200} xcodebuild test-without-building -xctestrun "$XCTESTRUN" \
    -destination id=$UDID -only-testing:AllowUITests/AllowPrompts/testAllowPrompts > "$P/$name.allow.log" 2>&1 < /dev/null &
  allow=$!
  for i in {1..90}; do grep -q ALLOW_WATCHING "$P/$name.allow.log" 2>/dev/null && break; sleep 1; done
  grep -q ALLOW_WATCHING "$P/$name.allow.log" && echo "allow helper watching" || echo "allow helper not watching yet (see $name.allow.log)"
fi
if [[ -z ${NO_WARMUP:-} ]]; then
  "$P/run_journey.sh" "${name}_warmup" integration_test/lan_warmup_test.dart --no-uninstall
  echo "warm-up exit $(cat $P/${name}_warmup.exit 2>/dev/null)"
fi
"$P/run_journey.sh" "$@"
rc=$?
[[ -n $allow ]] && { kill $allow 2>/dev/null; wait $allow 2>/dev/null; }
grep -hE 'ALLOW_TAPPED|ALERT_SEEN' "$P/$name.allow.log" 2>/dev/null | sort | uniq -c
exit $rc
