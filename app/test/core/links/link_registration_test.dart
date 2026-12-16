import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

/// A hub's QR code is a camstead://pair link. A phone's camera app hands it
/// to Camstead only when the app registers the scheme; without it the
/// iPhone's camera said "No usable data found" (2026-12-08).
void main() {
  test('the iPhone app registers camstead:// and keeps the router out', () {
    final plist = File('ios/Runner/Info.plist').readAsStringSync();
    final schemes = RegExp(
      r'<key>CFBundleURLSchemes</key>\s*<array>\s*<string>([^<]+)</string>',
    ).allMatches(plist).map((m) => m.group(1)).toList();
    expect(schemes, contains('camstead'));
    expect(
      plist,
      matches(RegExp(r'<key>FlutterDeepLinkingEnabled</key>\s*<false/>')),
    );
  });

  test('the Android app takes camstead://pair links in its main activity', () {
    final manifest = File('android/app/src/main/AndroidManifest.xml')
        .readAsStringSync();
    final activity = RegExp(
      r'<activity\s+android:name="\.MainActivity".*?</activity>',
      dotAll: true,
    ).firstMatch(manifest)!.group(0)!;
    final filter = RegExp(
      '<intent-filter>(?:(?!</intent-filter>).)*android:scheme="camstead"(?:(?!</intent-filter>).)*</intent-filter>',
      dotAll: true,
    ).firstMatch(activity)?.group(0);
    expect(filter, isNotNull);
    expect(filter, contains('android.intent.action.VIEW'));
    expect(filter, contains('android.intent.category.BROWSABLE'));
    expect(filter, contains('android:host="pair"'));
    expect(
      activity,
      contains(
        '<meta-data android:name="flutter_deeplinking_enabled" android:value="false" />',
      ),
    );
  });
}
