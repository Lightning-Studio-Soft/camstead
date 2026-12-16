#!/bin/zsh -l
# On the Mac: the iOS Notification Service Extension's decryption
# (ios/NotificationService) against contracts/fixtures/push/ (event.json,
# picture.json, ring.json,
# ios_share.json).
#   tool/test_push_extension.sh
set -euo pipefail
cd "${0:A:h}/.."
OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
xcrun swiftc -O -o "$OUT/push_alert_test" \
  ios/NotificationService/PushAlert.swift ios/NotificationService/PushShare.swift \
  ios/NotificationServiceTests/main.swift
"$OUT/push_alert_test" ../contracts/fixtures/push/event.json \
  ../contracts/fixtures/push/ios_share.json ../contracts/fixtures/push/picture.json \
  ../contracts/fixtures/push/ring.json
