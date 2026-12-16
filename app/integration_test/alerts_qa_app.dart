import 'dart:async';
import 'dart:io';

import 'package:camstead/bootstrap.dart';
import 'package:camstead/core/env/env.dart';
import 'package:firebase_messaging/firebase_messaging.dart';
import 'package:flutter/foundation.dart';
import 'package:path_provider/path_provider.dart';

/// The real app for the alerts QA on the iOS Simulator
/// (docs/qa/2026-12-13-alerts): `main.dart`'s app, installed and started by
/// the host like any other, plus the phone's APNs token left in the app's
/// own container for the host's stand-in relay (never a log). A debug build:
/// `flutter build ios --simulator --debug --target integration_test/alerts_qa_app.dart
/// --dart-define-from-file=env/push-ios-qa.json`.
Future<void> main() async {
  await bootstrap(Env.fromDefines());
  unawaited(_leaveToken());
}

Future<void> _leaveToken() async {
  final file = File(
    '${(await getApplicationDocumentsDirectory()).path}/push_qa_apns_token',
  );
  // iOS gives the token a moment after the permission is granted, and
  // Firebase starts with the push service.
  for (var i = 0; i < 100000; i++) {
    try {
      final token = await FirebaseMessaging.instance.getAPNSToken();
      if (token != null) {
        if (!file.existsSync() || await file.readAsString() != token) {
          await file.writeAsString(token);
        }
        debugPrint('CAMSTEAD_RESULT the APNs token is in the container');
        return;
      }
    } on Object {
      // Firebase isn't up yet.
    }
    await Future<void>.delayed(const Duration(seconds: 2));
  }
}
