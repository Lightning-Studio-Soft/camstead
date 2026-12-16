import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

/// QA only: copied into app/integration_test/ for a phone run. iOS asks for Local
/// Network access on the first LAN connection of every fresh install, and
/// a connection made while that prompt is up fails. Run with
/// `--no-uninstall` while the Allow helper taps Allow; the next
/// `flutter test` installs over this app and keeps the permission. Touches
/// nothing in the app (no launch, no storage) and only opens and closes a
/// TCP connection to WARMUP_HOST (the Mac, not the camera).
const _host = String.fromEnvironment('WARMUP_HOST', defaultValue: '192.0.2.10');
const _port = int.fromEnvironment('WARMUP_PORT', defaultValue: 22);

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  testWidgets('Local Network allowed', (tester) async {
    final end = DateTime.now().add(const Duration(seconds: 60));
    Object? last;
    while (DateTime.now().isBefore(end)) {
      try {
        final s = await Socket.connect(_host, _port, timeout: const Duration(seconds: 3));
        s.destroy();
        debugPrint('CAMSTEAD_RESULT LAN reachable');
        return;
      } catch (e) {
        last = e;
        await Future<void>.delayed(const Duration(seconds: 1));
      }
    }
    fail('LAN still unreachable: $last');
  });
}
