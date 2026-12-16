import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/camera_controls_screen.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  testWidgets('demo live controls and camera settings', (tester) async {
    await launchApp(tester);
    final sessions = GetIt.I<HubSessions>();
    final router = GetIt.I<GoRouter>();
    final themes = GetIt.I<ThemeCubit>();
    if (!sessions.isDemo) {
      router.go(AppRoutes.welcome);
      await tapOn(tester, find.byKey(const Key('welcome.demo')));
    }
    await waitFor(tester, find.byKey(const Key('camera.${DemoHub.livingId}')));
    for (final theme in ['lagoon', 'lagoon_night', 'sunrise']) {
      await themes.reset();
      await themes.selectTheme(theme);
      router.go(AppRoutes.cameras);
      await pumpFor(tester, const Duration(seconds: 1));
      await tester.tap(find.byKey(const Key('camera.${DemoHub.livingId}')));
      await waitFor(tester, find.text('Live · Standard'));
      await tester.tap(find.byKey(const Key('live.sound')));
      await tester.tap(find.byKey(const Key('live.talk')));
      await shot(tester, '${theme}_01_live_controls');
      await tester.tap(find.byKey(const Key('live.talk')));
      router.go(SettingsPaths.cameraControls(DemoHub.livingId));
      await pumpFor(tester, const Duration(seconds: 1));
      await shot(tester, '${theme}_02_settings');
      var index = 3;
      for (final section in cameraSettingsSections) {
        router.go(SettingsPaths.cameraSection(DemoHub.livingId, section));
        await pumpFor(tester, const Duration(seconds: 1));
        await shot(
          tester,
          '${theme}_${(index++).toString().padLeft(2, '0')}_$section',
        );
      }
    }
  });
}
