import 'dart:async';

import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Every clip card in History (keyed by the clip id).
final Finder clipCards = find.byWidgetPredicate(
  (w) =>
      w.key is ValueKey<String> &&
      (w.key! as ValueKey<String>).value.startsWith('clip.0'),
);

/// QA screenshots of every main screen in demo mode, once per theme in
/// SHOT_THEMES. Run through tool/capture_shots.sh (make screenshots), which
/// takes the device screenshot each time this prints a marker.
const themes = String.fromEnvironment(
  'SHOT_THEMES',
  defaultValue: 'lagoon,lagoon_night,sunrise',
);

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('screenshots', (tester) async {
    await launchApp(tester);
    final router = GetIt.I<GoRouter>();
    final sessions = GetIt.I<HubSessions>();
    final cubit = GetIt.I<ThemeCubit>();
    Future<void> go(String path) async {
      router.go(path);
      await pumpFor(tester, const Duration(milliseconds: 1500));
    }

    Future<void> open(
      String path,
      String name, {
      Duration wait = const Duration(milliseconds: 1500),
    }) async {
      unawaited(router.push(path));
      await pumpFor(tester, wait);
      await shot(tester, name);
      router.pop();
      await pumpFor(tester, const Duration(milliseconds: 800));
    }

    for (final theme in themes.split(',')) {
      await cubit.reset();
      await cubit.selectTheme(theme);
      if (sessions.isDemo) await sessions.leaveDemo();
      await go(AppRoutes.welcome);
      await shot(tester, '${theme}_01_welcome');

      await tapOn(tester, find.byKey(const Key('welcome.demo')));
      await waitFor(
        tester,
        find.byKey(const Key('camera.${DemoHub.livingId}')),
      );
      await pumpFor(tester, const Duration(seconds: 2));
      await shot(tester, '${theme}_02_cameras');

      await tester.tap(find.byKey(const Key('camera.${DemoHub.livingId}')));
      await waitFor(tester, find.text('Live · Standard'));
      await shot(tester, '${theme}_03_camera_view');
      await tester.tap(find.byKey(const Key('live.back')));
      await pumpFor(tester, const Duration(seconds: 1));

      await tester.tap(find.byKey(const Key('tab.history')));
      await pumpFor(tester, const Duration(seconds: 2));
      await shot(tester, '${theme}_04_history');
      await tester.tap(clipCards.first);
      await pumpFor(tester, const Duration(seconds: 4));
      await shot(tester, '${theme}_05_clip_player');
      await tester.pageBack();
      await pumpFor(tester, const Duration(seconds: 1));

      await tester.tap(find.byKey(const Key('tab.settings')));
      await pumpFor(tester, const Duration(seconds: 1));
      await shot(tester, '${theme}_06_settings');
      await open(SettingsPaths.appearance, '${theme}_07_appearance');
      await open(SettingsPaths.themes, '${theme}_08_themes');
      unawaited(router.push(SettingsPaths.hub));
      await pumpFor(tester, const Duration(milliseconds: 1500));
      await shot(tester, '${theme}_09_hub');
      await tester.tap(find.byKey(const Key('hub.invite')));
      await pumpFor(tester, const Duration(seconds: 2));
      await shot(tester, '${theme}_10_invite');
      await tester.tapAt(const Offset(20, 80));
      await pumpFor(tester, const Duration(seconds: 1));
      router.pop();
      await pumpFor(tester, const Duration(milliseconds: 800));
      await open(
        AppRoutes.pair,
        '${theme}_11_pair',
        wait: const Duration(seconds: 3),
      );
      await open(
        AppRoutes.addCamera,
        '${theme}_12_add_camera',
        wait: const Duration(seconds: 3),
      );
      await go(AppRoutes.cameras);
    }

    // The other two camera layouts, default theme.
    await cubit.reset();
    await cubit.selectTheme('lagoon');
    for (final layout in [GridLayout.large, GridLayout.list]) {
      await cubit.setGrid(layout);
      await go(AppRoutes.cameras);
      await shot(tester, 'layout_${layout.name}');
    }

    // Customized: a rose accent, Manrope, round corners on Lagoon.
    await cubit.setGrid(GridLayout.grid);
    await cubit.setAccent(338);
    await cubit.setFontPair('manrope');
    await cubit.setCorners(CornerStyle.round);
    await go(AppRoutes.cameras);
    await shot(tester, 'custom_cameras');
    await open(SettingsPaths.appearance, 'custom_appearance');
    await cubit.reset();
  });
}
