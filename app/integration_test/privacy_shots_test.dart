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

/// Demo privacy mode: switch it on from live view, see the grid while the
/// camera sleeps, and wake it from the panel over the video.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  testWidgets('demo privacy mode', (tester) async {
    await launchApp(tester);
    final sessions = GetIt.I<HubSessions>();
    final router = GetIt.I<GoRouter>();
    final themes = GetIt.I<ThemeCubit>();
    if (!sessions.isDemo) {
      router.go(AppRoutes.welcome);
      await tapOn(tester, find.byKey(const Key('welcome.demo')));
    }
    final living = find.byKey(const Key('camera.${DemoHub.livingId}'));
    await waitFor(tester, living);
    for (final theme in ['lagoon', 'lagoon_night', 'sunrise']) {
      await themes.reset();
      await themes.selectTheme(theme);
      router.go(AppRoutes.cameras);
      await pumpFor(tester, const Duration(seconds: 1));
      await tester.tap(living);
      await waitFor(tester, find.text('Live · Standard'));
      final privacy = find.byKey(const Key('live.privacy'));
      await tester.ensureVisible(privacy);
      await pumpFor(tester, const Duration(milliseconds: 500));
      await shot(tester, '${theme}_01_live');

      await tester.tap(privacy);
      final panel = find.byKey(const Key('live.privacyPanel'));
      await waitFor(tester, panel);
      await tester.ensureVisible(panel);
      await shot(tester, '${theme}_02_privacy_on');

      router.go(AppRoutes.cameras);
      await waitFor(tester, find.text('Privacy on'));
      await shot(tester, '${theme}_03_grid_asleep');

      await tester.tap(living);
      await waitFor(tester, panel);
      await tester.tap(find.byKey(const Key('live.privacyOff')));
      await waitFor(tester, find.text('Live · Standard'));
      await shot(tester, '${theme}_04_awake');
    }
  });
}
