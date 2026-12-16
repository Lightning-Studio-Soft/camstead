import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// QA screenshots of the desktop app (ADR 0109) in its window, demo mode
/// only: Welcome, pairing by link (no scanner on Windows and Linux), the
/// cameras beside live view, History's clip playing, Settings, its Hub
/// page and Notifications, in each of SHOT_THEMES. Run on the desktop
/// itself (`-d linux`, `-d macos`, `-d windows`) through
/// docs/qa/2026-10-26-desktop-clients/linux/shots.sh, which saves the
/// screen at each CAMSTEAD_SHOT.
/// SHOT_SKIP_PAIR: no pair screen (a Mac's scanner would ask for the
/// camera on the owner's screen).
const skipPair = bool.fromEnvironment('SHOT_SKIP_PAIR');
const themes = String.fromEnvironment(
  'SHOT_THEMES',
  defaultValue: 'lagoon,lagoon_night,sunrise',
);

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('desktop screenshots', (tester) async {
    final caps = PlatformCaps.current;
    debugPrint(
      'CAMSTEAD_RESULT platform ${caps.os.name} native ${caps.native} '
      'scanner ${caps.qrScanner}',
    );
    await launchApp(tester);
    var n = 0;
    Future<void> snap(String what) =>
        shot(tester, '${(++n).toString().padLeft(2, '0')}_$what');
    Future<void> tap(Finder f, [int ms = 1500]) async {
      await tapOn(tester, f);
      await pumpFor(tester, Duration(milliseconds: ms));
    }

    final size = tester.view.physicalSize / tester.view.devicePixelRatio;
    debugPrint(
      'CAMSTEAD_RESULT window ${size.width.round()}×${size.height.round()}',
    );

    await snap('welcome');
    if (!skipPair) {
      await tap(find.byKey(const Key('welcome.pair')));
      await snap('pair');
      final linkCard = find.byKey(const Key('pair.linkCard'));
      debugPrint(
        'CAMSTEAD_RESULT pair ${linkCard.evaluate().isEmpty ? 'scanner' : 'link'}',
      );
      await tester.pageBack();
      await pumpFor(tester, const Duration(seconds: 1));
    }

    await enterDemo(tester);
    final router = GetIt.I<GoRouter>();
    final themeCubit = GetIt.I<ThemeCubit>();
    for (final name in themes.split(',')) {
      await themeCubit.selectTheme(name);
      router.go(AppRoutes.cameras);
      await pumpFor(tester, const Duration(seconds: 2));
      await snap('${name}_cameras');

      await tap(find.byKey(const Key('camera.${DemoHub.livingId}')), 4000);
      await snap('${name}_live');
      final close = find.byKey(const Key('live.close'));
      await tap(
        close.evaluate().isNotEmpty
            ? close
            : find.byKey(const Key('live.back')),
        1200,
      );

      await tap(find.byKey(const Key('tab.history')), 2500);
      await tap(
        find.byWidgetPredicate(
          (w) =>
              w.key is ValueKey<String> &&
              (w.key! as ValueKey<String>).value.startsWith('clip.0'),
        ),
        5000,
      );
      await snap('${name}_clip');
      final closeClip = find.byKey(const Key('clip.close'));
      if (closeClip.evaluate().isNotEmpty) {
        await tap(closeClip, 1200);
      } else {
        await tester.pageBack();
        await pumpFor(tester, const Duration(milliseconds: 1200));
      }

      await tap(find.byKey(const Key('tab.settings')), 2000);
      await snap('${name}_settings');
      await tap(find.byKey(const Key('settings.hub')), 2500);
      await snap('${name}_hub');
      await tap(find.byKey(const Key('tab.settings')), 1500);
      await tap(find.byKey(const Key('settings.alerts')), 2500);
      await snap('${name}_notifications');
    }
  });
}
