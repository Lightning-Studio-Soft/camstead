#!/usr/bin/env bash
# Journeys 1b, 2, 3 and 4 one after another, each in its own camera-lock
# hold, each with the Allow helper and the Local Network warm-up; stops
# when the phone is found locked (exit 75).
S=$(dirname "$0")
run() { bash "$S/locked_run.sh" "$@"; rc=$?; echo "### $1 done: rc=$rc at $(date +%T)"; [ $rc -eq 75 ] && { echo "### stopping: phone locked"; exit 75; }; }
run organize ./journey.sh organize integration_test/organize_phone_only_test.dart --dart-define=CAM_HOST=${CAM_HOST:?set CAM_HOST} --dart-define=CLOUD_URL=https://api.mycamstead.com
run manual ./manual_hub.sh manual "$CAM_HOST"
run record_always_run env CAM_HOST="$CAM_HOST" ./record_always_run.sh
run phone_only ./journey.sh phone_only integration_test/phone_only_test.dart --dart-define=CAM_FACTORY=true --dart-define=CAM_HOST="$CAM_HOST"
echo "### chain finished at $(date +%T)"
