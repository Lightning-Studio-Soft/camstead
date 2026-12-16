import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Against a real hub whose clips have been copied to a bucket and dropped
/// from the hub (`hubDays` 0): History plays a clip that only the bucket
/// has, and Settings → Clip storage shows the copies. Pairs with PAIR_URI,
/// reaching the hub at HUB_HOST (10.0.2.2 on the emulator), and unpairs
/// itself. The QA camera is an ffmpeg test pattern, so frames can be kept.
const pairUri = String.fromEnvironment('PAIR_URI');
const hubHost = String.fromEnvironment('HUB_HOST', defaultValue: '10.0.2.2');

final Finder clipCards = find.byWidgetPredicate(
  (w) =>
      w.key is ValueKey<String> &&
      (w.key! as ValueKey<String>).value.startsWith('clip.0'),
);

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('real hub: History plays a clip from the bucket', (tester) async {
    expect(pairUri, startsWith('camstead://pair?'), reason: 'pass PAIR_URI');
    final link = pairUri.replaceFirstMapped(
      RegExp('a=[^&:]+:'),
      (_) => 'a=$hubHost:',
    );
    await launchApp(tester);
    final sessions = GetIt.I<HubSessions>();
    final router = GetIt.I<GoRouter>();
    if (sessions.isDemo) await sessions.leaveDemo();
    router.go(AppRoutes.pair);
    await waitFor(tester, find.byKey(const Key('pair.paste')));
    await tester.tap(find.byKey(const Key('pair.paste')));
    await waitFor(tester, find.byKey(const Key('pair.link')));
    await tester.enterText(find.byKey(const Key('pair.link')), link);
    await tester.tap(find.byKey(const Key('pair.submit')));
    await waitFor(
      tester,
      find.byKey(const Key('pair.open')),
      timeout: const Duration(seconds: 30),
    );
    final hub = sessions.require;
    addTearDown(() async {
      final devices = (await hub.devices()).valueOrNull ?? const [];
      for (final d in devices.where((d) => d.current)) {
        await hub.removeDevice(d.id);
      }
    });
    await tester.tap(find.byKey(const Key('pair.open')));
    await finishAwaySetup(tester);

    final target = (await hub.storageTarget()).valueOrNull;
    expect(target?.target, isA<BucketTarget>());
    expect(target?.hubDays, 0, reason: 'clips live only in the bucket');
    debugPrint(
      'CAMSTEAD_RESULT target: bucket, copied ${target?.status?.copied}, '
      'waiting ${target?.status?.pending}',
    );

    await waitFor(tester, find.byKey(const Key('tab.history')));
    await tester.tap(find.byKey(const Key('tab.history')));
    await waitFor(tester, clipCards, timeout: const Duration(seconds: 20));
    await shot(tester, '01_history');

    final started = DateTime.now();
    await tester.tap(clipCards.first);
    await waitFor(
      tester,
      find.byKey(const Key('clip.scrubber')),
      timeout: const Duration(seconds: 30),
    );
    debugPrint(
      'CAMSTEAD_RESULT bucket clip ready to play after '
      '${DateTime.now().difference(started).inMilliseconds} ms',
    );
    await pumpFor(tester, const Duration(seconds: 3));
    await shot(tester, '02_clip_from_bucket');

    router.go(AppRoutes.settings);
    await waitFor(tester, find.byKey(const Key('settings.storage')));
    await shot(tester, '03_settings');
    unawaited(router.push<void>(SettingsPaths.storage));
    await waitFor(tester, find.byKey(const Key('storage.secret')));
    await pumpFor(tester, const Duration(seconds: 1));
    await shot(tester, '04_clip_storage');
    // The copy status sits below the form (the list builds it on scroll).
    await tester.drag(
      find.byKey(const Key('storage.list')),
      const Offset(0, -1600),
    );
    await waitFor(tester, find.byKey(const Key('storage.copied')));
    await pumpFor(tester, const Duration(seconds: 1));
    await shot(tester, '05_clip_storage_status');
  });
}
