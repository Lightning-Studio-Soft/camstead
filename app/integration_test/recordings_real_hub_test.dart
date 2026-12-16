import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/recordings/presentation/cubit/recordings_cubit.dart';
import 'package:camstead/features/recordings/presentation/screens/recordings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Against a real hub with a camera that has an SD card: pair with PAIR_URI
/// (reaching the hub at HUB_HOST), open the camera, then SD card
/// recordings, and play the newest recording and an older one. Unpairs
/// itself. Real frames: keep screenshots private (never in git).
const pairUri = String.fromEnvironment('PAIR_URI');
const hubHost = String.fromEnvironment('HUB_HOST', defaultValue: '10.0.2.2');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('real hub: SD card recordings play', (tester) async {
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

    final cameras = (await hub.cameras()).valueOrNull ?? const [];
    final camera = cameras.firstWhere(
      (c) => c.capabilities.sdCard,
      orElse: () => fail('no camera with an SD card'),
    );
    final tile = find.byKey(Key('camera.${camera.id}'));
    await waitFor(tester, tile);
    await tester.tap(tile);
    final entry = find.byKey(const Key('live.recordings'));
    await waitFor(tester, entry, timeout: const Duration(seconds: 20));
    await tester.ensureVisible(entry);
    await pumpFor(tester, const Duration(milliseconds: 500));
    var started = DateTime.now();
    await tester.tap(entry);

    RecordingsState state() => tester
        .element(find.byType(RecordingsView))
        .read<RecordingsCubit>()
        .state;
    await waitFor(
      tester,
      find.byKey(const Key('recordings.timeline')),
      timeout: const Duration(seconds: 30),
      onTimeout: () {
        final views = find.byType(RecordingsView).evaluate();
        debugPrint(
          'CAMSTEAD_RESULT no timeline: '
          '${views.isEmpty ? 'screen not open' : state()}',
        );
      },
    );
    debugPrint(
      'CAMSTEAD_RESULT days with recordings: ${state().days.length}, '
      'newest day: ${state().recordings.length} recordings, '
      'listed after ${DateTime.now().difference(started).inMilliseconds} ms',
    );
    for (var i = 0; i < 300 && state().source == null; i++) {
      await pumpFor(tester, const Duration(milliseconds: 100));
    }
    expect(state().source, isNotNull, reason: '${state().failure}');
    debugPrint(
      'CAMSTEAD_RESULT newest recording ready after '
      '${DateTime.now().difference(started).inMilliseconds} ms '
      '(${state().selected?.sizeBytes} bytes)',
    );
    await pumpFor(tester, const Duration(seconds: 3));
    await shot(tester, 'private_01_recordings');

    // An older day, its oldest recording.
    if (state().days.length > 1) {
      final day = state().days[1];
      await tester.tap(find.byKey(Key('recordings.day.${day.day}')));
      for (
        var i = 0;
        i < 300 && (state().loadingDay || state().day != day);
        i++
      ) {
        await pumpFor(tester, const Duration(milliseconds: 100));
      }
      final oldest = state().recordings.last;
      final row = find.byKey(Key('recordings.${oldest.id}'));
      await tester.scrollUntilVisible(
        row,
        400,
        scrollable: find
            .descendant(
              of: find.byKey(const Key('recordings.list')),
              matching: find.byType(Scrollable),
            )
            .first,
      );
      await tester.ensureVisible(row);
      await pumpFor(tester, const Duration(milliseconds: 800));
      started = DateTime.now();
      await tester.tap(row);
      for (
        var i = 0;
        i < 300 && (state().selected != oldest || state().source == null);
        i++
      ) {
        await pumpFor(tester, const Duration(milliseconds: 100));
      }
      expect(
        state().source,
        isNotNull,
        reason:
            'selected ${state().selected?.id == oldest.id}, '
            'progress ${state().progress}, failure ${state().failure}',
      );
      debugPrint(
        'CAMSTEAD_RESULT older day (${day.month}/${day.day}, '
        '${state().recordings.length} recordings): oldest ready after '
        '${DateTime.now().difference(started).inMilliseconds} ms',
      );
      await pumpFor(tester, const Duration(seconds: 2));
      await shot(tester, 'private_02_older');
    }
  });
}
