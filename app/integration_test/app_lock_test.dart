import 'dart:async';

import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/lock/data/lock_store.dart';
import 'package:camstead/features/lock/domain/lock_settings.dart';
import 'package:camstead/features/lock/lock_routes.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Phase 2c app lock (ADR 0009) on a device: turn on a PIN, start the app
/// again, and it opens only after the right PIN. Demo mode (no hub).
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  LockStore store() => LockStore(secrets: GetIt.I(), prefs: GetIt.I());

  Future<void> pin(WidgetTester tester, String digits) async {
    for (final d in digits.split('')) {
      await tester.tap(find.byKey(Key('lock.key.$d')));
      await pumpFor(tester, const Duration(milliseconds: 150));
    }
    // Choosing a PIN has Next; confirming and unlocking submit by themselves.
    final next = find.byKey(const Key('lock.next'));
    if (next.evaluate().isNotEmpty) await tester.tap(next);
    await pumpFor(tester, const Duration(seconds: 2));
  }

  testWidgets('with a PIN, the app opens only after it', (tester) async {
    await launchApp(tester);
    addTearDown(() async {
      await store().clearSecret();
      await store().saveSettings(const LockSettings());
    });
    final sessions = GetIt.I<HubSessions>();
    if (!sessions.isDemo) await sessions.startDemo();
    final router = GetIt.I<GoRouter>()..go(AppRoutes.settings);
    await pumpFor(tester, const Duration(seconds: 1));
    unawaited(router.push(LockPaths.settings));
    await waitFor(tester, find.byKey(const Key('lock.enabled')));
    await tester.tap(find.byKey(const Key('lock.enabled')));
    await waitFor(tester, find.byKey(const Key('lock.key.2')));
    await shot(tester, 'lock_01_choose');
    await pin(tester, '2580');
    await pin(tester, '2580');
    await waitFor(tester, find.byKey(const Key('lock.method')));
    final settings = await store().settings();
    expect(settings.enabled, isTrue);
    result('PIN set; lock on');
    // Screenshots: FLAG_SECURE would blank them (QA only).
    if (settings.hideInSwitcher) {
      await tester.tap(find.byKey(const Key('lock.hideInSwitcher')));
      await pumpFor(tester, const Duration(seconds: 1));
    }

    // A fresh start: the app comes up behind the lock.
    await launchApp(tester);
    await waitFor(tester, find.byKey(const Key('lock.screen')));
    await shot(tester, 'lock_02_cold_start');
    await pin(tester, '1111');
    expect(find.byKey(const Key('lock.screen')), findsOneWidget);
    expect(find.text('Wrong PIN'), findsOneWidget);
    result('a wrong PIN keeps it locked');
    await shot(tester, 'lock_03_wrong');
    await pin(tester, '2580');
    await waitFor(
      tester,
      find.textContaining('Living Room'),
      timeout: const Duration(seconds: 10),
    );
    expect(find.byKey(const Key('lock.screen')), findsNothing);
    result('the right PIN opens it');
    await shot(tester, 'lock_04_open');
  });
}

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');
