import 'dart:convert';

import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/updates/app_updates.dart';

import 'fakes.dart';

/// [AppUpdates] that has read [version] from a release with a download for
/// every computer (the running app is 0.1.0+23), as [version]+[build].
Future<AppUpdates> seededUpdates(
  LocalPrefs prefs, {
  String version = '0.2.0',
  int build = 31,
  AppOs os = AppOs.linux,
}) async {
  final u = AppUpdates(
    prefs: prefs,
    clock: testClock,
    version: '0.1.0',
    build: 23,
    os: os,
    url: Uri.parse('https://example.test/release.json'),
    fetch: (_) async => jsonEncode({
      'name': 'camstead',
      'version': version,
      'build': build,
      'files': [
        {'platform': 'linux-x86_64'},
        {'platform': 'macos-universal'},
        {'platform': 'windows-x86_64'},
      ],
    }),
  );
  await u.check();
  return u;
}
