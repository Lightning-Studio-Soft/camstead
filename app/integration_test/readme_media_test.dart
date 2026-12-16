import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// The README's pictures and its short video, in demo mode only (rule 11):
/// five phone screenshots (cameras, live view, History, Add camera, Plans),
/// then a recorded walk: cameras → live view → an event's clip → Away.
/// Run through docs/media/make_media.sh, which takes a screenshot at each `CAMSTEAD_SHOT`, records the screen between
/// `CAMSTEAD_REC start` and `CAMSTEAD_REC stop`, and taps the screen itself
/// at each `CAMSTEAD_TAP x y`: real touches show as Android's touch dots,
/// where the test's own taps would leave its crosshairs in the picture.
void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('readme media', (tester) async {
    binding.shouldPropagateDevicePointerEvents = true;
    addTearDown(() => binding.shouldPropagateDevicePointerEvents = false);
    await launchApp(
      tester,
      env: const Env(name: 'e2e', devMenu: false, demoLiveEvents: false),
    );
    final router = GetIt.I<GoRouter>();
    final sessions = GetIt.I<HubSessions>();
    await GetIt.I<ThemeCubit>().reset();
    await GetIt.I<ThemeCubit>().selectTheme('lagoon');

    /// A real touch on [finder]'s centre, made by the host, then [until]
    /// shown (the host's tap comes a moment later).
    Future<void> touch(
      Finder finder, {
      Finder? until,
      int settleMs = 400,
    }) async {
      final c = tester.getCenter(finder.first);
      final dpr = tester.view.devicePixelRatio;
      debugPrint(
        'CAMSTEAD_TAP ${(c.dx * dpr).round()} ${(c.dy * dpr).round()}',
      );
      if (until != null) await waitFor(tester, until);
      await pumpFor(tester, Duration(milliseconds: settleMs));
    }

    if (!sessions.isDemo) await sessions.startDemo();
    await sessions.active!.setMode(HubMode.home);
    router.go(AppRoutes.cameras);
    final living = find.byKey(const Key('camera.${DemoHub.livingId}'));
    await waitFor(tester, living);
    await pumpFor(tester, const Duration(seconds: 3));

    // The screenshots, reached without touching the screen.
    await shot(tester, '01_cameras');
    unawaited(router.push(AppRoutes.camera(DemoHub.livingId)));
    await waitFor(tester, find.text('Live · Standard'));
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, '02_live');
    router.pop();
    await pumpFor(tester, const Duration(seconds: 1));

    router.go(AppRoutes.history);
    await waitFor(tester, find.byKey(const Key('history.list')));
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, '03_history');

    unawaited(router.push(AppRoutes.addCamera));
    await pumpFor(tester, const Duration(seconds: 3));
    await shot(tester, '04_add_camera');
    router.pop();
    await pumpFor(tester, const Duration(seconds: 1));

    // Plans opened on Free: what costs nothing, and the extras beside it.
    router.go(AppRoutes.plus);
    await waitFor(tester, find.byKey(const Key('plans.tab.free')));
    await pumpFor(tester, const Duration(seconds: 1));
    await touch(
      find.byKey(const Key('plans.tab.free')),
      until: find.text('Free, always'),
      settleMs: 1000,
    );
    await shot(tester, '05_plans');

    // The video: the cameras, a live view, an event's clip, then Away.
    router.go(AppRoutes.cameras);
    await waitFor(tester, living);
    await pumpFor(tester, const Duration(seconds: 2));
    debugPrint('CAMSTEAD_REC start');
    await pumpFor(tester, const Duration(milliseconds: 1000));

    final history = find.byKey(const Key('tab.history'));
    final clip = find.byWidgetPredicate(
      (w) =>
          w.key is ValueKey<String> &&
          (w.key! as ValueKey<String>).value.startsWith('clip.0'),
    );
    await touch(living, until: find.text('Live · Standard'), settleMs: 1800);
    await touch(find.byKey(const Key('live.back')), until: history);
    await touch(history, until: clip);
    await touch(
      clip,
      until: find.byKey(const Key('clip.scrubber')),
      settleMs: 2400,
    );
    await touch(
      find.byType(BackButton),
      until: find.byKey(const Key('tab.cameras')),
    );
    await touch(
      find.byKey(const Key('tab.cameras')),
      until: find.byKey(const Key('mode.away')),
    );
    await touch(find.byKey(const Key('mode.away')), settleMs: 1800);
    debugPrint('CAMSTEAD_REC stop');
    await pumpFor(tester, const Duration(seconds: 2));
    binding.shouldPropagateDevicePointerEvents = false;
  });
}
