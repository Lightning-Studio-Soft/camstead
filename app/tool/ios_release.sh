#!/bin/zsh -l
# Camstead's App Store build, on the Mac (`~/dev/camstead`, synced from this
# tree; see app/AGENTS.md → App icon and signing):
#  1. archive with automatic development signing through the App Store
#     Connect API key (private/apple/app-store-connect);
#  2. export an .ipa signed with Camstead's Apple Distribution certificate
#     and the "Camstead App Store" profiles, the app's, the notification
#     extension's and the Matter extension's (ADR 0102;
#     private/apple/distribution, set up by tool/mac_signing_keychain.sh);
#  3. check the .ipa holds those three bundles, each with its profile.
# DESTINATION=upload sends the build to App Store Connect (TestFlight): a
# store upload, only with a maintainer's OK (AGENTS.md rule 9).
# SKIP_ARCHIVE=1 re-exports the last archive.
#   tool/ios_release.sh <env> <build number>
set -uo pipefail
ENV_NAME=${1:-prod}
BUILD=${2:?build number}
DESTINATION=${DESTINATION:-export}
ROOT=${ROOT:-~/dev/camstead}
ASC_KEY_ID=${ASC_KEY_ID:?set ASC_KEY_ID}
ASC_ISSUER=${ASC_ISSUER:?set ASC_ISSUER}
KEY=${ASC_KEY_FILE:-$ROOT/private/apple/app-store-connect/AuthKey_$ASC_KEY_ID.p8}
DIST=$ROOT/private/apple/distribution
DEV_KC=${DEV_KC:-}
OUT=$ROOT/app/build/ios-release
# Xcode.app unless DEVELOPER_DIR names another (an Xcode update waiting for
# its first launch: DEVELOPER_DIR=/Applications/Xcode-27.1.app/Contents/Developer).
export DEVELOPER_DIR=${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer} LANG=en_US.UTF-8
FLUTTER=~/fvm/versions/3.47.5/bin/flutter
AUTH=(-allowProvisioningUpdates -authenticationKeyPath "$KEY"
  -authenticationKeyID "$ASC_KEY_ID"
  -authenticationKeyIssuerID "$ASC_ISSUER")

if [ -n "$DEV_KC" ] && [ -f "$DEV_KC/keychain-password" ]; then
  security unlock-keychain -p "$(cat "$DEV_KC/keychain-password")" "$DEV_KC/review.keychain-db" || exit 1
fi
security unlock-keychain -p "$(cat "$DIST/keychain-password")" "$DIST/camstead.keychain-db" || exit 1
trap '[ -n "$DEV_KC" ] && security lock-keychain "$DEV_KC/review.keychain-db" 2>/dev/null; security lock-keychain "$DIST/camstead.keychain-db"' EXIT

cd $ROOT/app || exit 1
if [ -z "${SKIP_ARCHIVE:-}" ]; then
  rm -rf "$OUT"; mkdir -p "$OUT"
  # The hub built into the app ("Phone only", ADR 0018).
  tool/build_native.sh ios >/dev/null || exit 1
  $FLUTTER pub get >/dev/null || exit 1
  $FLUTTER build ios --release --config-only --build-number "$BUILD" \
    --dart-define-from-file=env/$ENV_NAME.json || exit 1
  xcodebuild -workspace ios/Runner.xcworkspace -scheme Runner -configuration Release \
    -destination 'generic/platform=iOS' -archivePath "$OUT/Runner.xcarchive" \
    "${AUTH[@]}" archive > "$OUT/archive.log" 2>&1
  echo "archive exit=$?"
  grep -E "error:|ARCHIVE (SUCCEEDED|FAILED)|Signing Identity|Provisioning Profile" "$OUT/archive.log" | sort -u | head -20
fi
rm -rf "$OUT/export"

cat > "$OUT/ExportOptions.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>method</key><string>app-store-connect</string>
  <key>destination</key><string>$DESTINATION</string>
  <key>teamID</key><string>365XF65394</string>
  <key>signingStyle</key><string>manual</string>
  <key>signingCertificate</key><string>Apple Distribution</string>
  <key>provisioningProfiles</key>
  <dict>
    <key>com.mycamstead.app</key><string>Camstead App Store</string>
    <key>com.mycamstead.app.NotificationService</key><string>Camstead Notification Service App Store</string>
    <key>com.mycamstead.app.Matter</key><string>Camstead Matter App Store</string>
  </dict>
  <key>uploadSymbols</key><true/>
  <key>manageAppVersionAndBuildNumber</key><false/>
</dict>
</plist>
PLIST

xcodebuild -exportArchive -archivePath "$OUT/Runner.xcarchive" -exportPath "$OUT/export" \
  -exportOptionsPlist "$OUT/ExportOptions.plist" "${AUTH[@]}" > "$OUT/export.log" 2>&1
echo "export exit=$?"
grep -E "error|EXPORT (SUCCEEDED|FAILED)|Upload|uploaded" "$OUT/export.log" | sort -u | head -20
ls -la "$OUT/export" 2>/dev/null || true

# The bundles and their profiles: the app, NotificationService and Matter
# (ADR 0102); three since the Matter extension, each with its own App
# Store profile. An upload leaves no .ipa here.
IPA=$(ls "$OUT"/export/*.ipa 2>/dev/null | head -1)
if [ -n "$IPA" ]; then
  CHECK=$(mktemp -d)
  unzip -q "$IPA" -d "$CHECK"
  bundles=("$CHECK"/Payload/*.app "$CHECK"/Payload/*.app/PlugIns/*.appex(N))
  for b in "${bundles[@]}"; do
    id=$(plutil -extract CFBundleIdentifier raw -o - "$b/Info.plist")
    profile=$(security cms -D -i "$b/embedded.mobileprovision" 2>/dev/null |
      plutil -extract Name raw -o - - 2>/dev/null)
    echo "bundle $id: ${profile:-no profile}"
  done
  count=${#bundles[@]}
  rm -rf "$CHECK"
  if [ "$count" -ne 3 ]; then
    echo "expected 3 bundles (app, NotificationService, Matter), found $count" >&2
    exit 1
  fi
fi
