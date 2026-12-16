#!/bin/zsh -l
# One-time, on the Mac: Camstead's signing keychain (Apple Distribution
# certificate from ~/dev/camstead/private/apple/distribution, and the
# Developer ID Application "Lightning Studio LLC" from ../developer-id for
# the macOS downloads: hub/release/README.md "Signing on the Mac")
# and the App Store profiles ("Camstead App Store", "Camstead
# Notification Service App Store" and "Camstead Matter App Store" for the
# extensions), for tool/ios_release.sh. Safe to run again (installs new
# profiles).
set -euo pipefail
D=~/dev/camstead/private/apple/distribution
KC=$D/camstead.keychain-db
PW="$(cat $D/keychain-password)"
if [ ! -e "$KC" ]; then
  security create-keychain -p "$PW" "$KC"
fi
security unlock-keychain -p "$PW" "$KC"
security set-keychain-settings -lut 21600 "$KC"
[ -f "$D/AppleWWDRCAG3.cer" ] && security import "$D/AppleWWDRCAG3.cer" -k "$KC" 2>/dev/null || true
if ! security find-certificate -c "Apple Distribution" "$KC" >/dev/null 2>&1; then
  security import $D/distribution.p12 -k "$KC" -P "$(cat $D/p12-password)" -T /usr/bin/codesign -T /usr/bin/security -T /usr/bin/productbuild
  security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$PW" "$KC" >/dev/null
fi
I=~/dev/camstead/private/apple/developer-id
if [ -f "$I/developer-id.p12" ] && ! security find-certificate -c "Developer ID Application: Lightning Studio LLC" "$KC" >/dev/null 2>&1; then
  security import $I/developer-id.p12 -k "$KC" -P "$(cat $I/p12-password)" -T /usr/bin/codesign -T /usr/bin/security -T /usr/bin/productbuild
  security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$PW" "$KC" >/dev/null
fi
# Notarization for the downloads, from the App Store Connect API key
# (ASC_KEY_ID and ASC_ISSUER as for tool/ios_release.sh; checked, then
# saved in this keychain as the profile "camstead-notary").
P8=~/dev/camstead/private/apple/app-store-connect/AuthKey_${ASC_KEY_ID:-}.p8
if [ -n "${ASC_KEY_ID:-}" ] && [ -n "${ASC_ISSUER:-}" ] && [ -f "$P8" ] &&
  ! xcrun notarytool history --keychain-profile camstead-notary --keychain "$KC" >/dev/null 2>&1; then
  xcrun notarytool store-credentials camstead-notary --key "$P8" --key-id "$ASC_KEY_ID" \
    --issuer "$ASC_ISSUER" --keychain "$KC"
fi
# Keep the existing search list and add ours.
current=("${(@f)$(security list-keychains -d user | sed -e 's/^ *"//' -e 's/"$//')}")
if [[ ${current[(Ie)$KC]} -eq 0 ]]; then
  security list-keychains -d user -s "${current[@]}" "$KC"
fi
security list-keychains -d user
security find-identity -v -p codesigning "$KC"
for profile in $D/camstead-app-store.mobileprovision \
  $D/camstead-notification-service-app-store.mobileprovision \
  $D/camstead-matter-app-store.mobileprovision; do
  UUID=$(security cms -D -i $profile | plutil -extract UUID raw -o - -)
  for dir in ~/Library/MobileDevice/Provisioning\ Profiles ~/Library/Developer/Xcode/UserData/Provisioning\ Profiles; do
    mkdir -p "$dir"; cp $profile "$dir/$UUID.mobileprovision"
  done
  echo "profile $UUID installed ($(basename $profile))"
done
security lock-keychain "$KC"
