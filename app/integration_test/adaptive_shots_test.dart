import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// QA screenshots of the adaptive layout (ADR 0108) in demo mode, on a
/// tablet, a foldable or an iPad: each tab in each orientation, two panes
/// (or one, where the window is narrow), live view beside the list and in
/// full screen, the live grid, History's clip and Settings' Hub page.
/// Run through tool/capture_shots.sh (`docs/qa/2026-10-26-adaptive-layout`):
/// `tool/capture_shots.sh DEVICE OUT integration_test/adaptive_shots_test.dart
/// --dart-define=SHOT_PREFIX=pixel_tablet`.
///
/// SHOT_ORIENTATIONS picks the orientations (`landscape,portrait`, or
/// `as_is` for a window the test can't turn: Split View, a free-form
/// window).
const prefix = String.fromEnvironment('SHOT_PREFIX', defaultValue: 'device');
const orientations = String.fromEnvironment(
  'SHOT_ORIENTATIONS',
  defaultValue: 'landscape,portrait',
);

/// Seconds to wait with a camera live, after its shot: a host script folds
/// or turns the device meanwhile (`CAMSTEAD_RESULT hold` says when), and
/// the page must still be there after.
const hold = int.fromEnvironment('SHOT_HOLD');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('adaptive layout screenshots', (tester) async {
    await launchApp(tester);
    await enterDemo(tester);
    final router = GetIt.I<GoRouter>();
    var n = 0;
    Future<void> snap(String what) =>
        shot(tester, '${prefix}_${(++n).toString().padLeft(2, '0')}_$what');
    Future<void> tap(Finder f, [int ms = 1500]) async {
      await tapOn(tester, f);
      await pumpFor(tester, Duration(milliseconds: ms));
    }

    /// Back from a pushed page, or closes the page beside the list.
    Future<void> back(String closeKey, String backKey) async {
      final close = find.byKey(Key(closeKey));
      await tap(
        close.evaluate().isNotEmpty ? close : find.byKey(Key(backKey)),
        1200,
      );
    }

    for (final o in orientations.split(',')) {
      if (o != 'as_is') {
        await SystemChrome.setPreferredOrientations(
          o == 'landscape'
              ? const [
                  DeviceOrientation.landscapeLeft,
                  DeviceOrientation.landscapeRight,
                ]
              : const [DeviceOrientation.portraitUp],
        );
        await pumpFor(tester, const Duration(seconds: 3));
      }
      // Names: the orientation, unless the window was set from outside.
      final at = o == 'as_is' ? '' : '${o}_';
      final size = tester.view.physicalSize / tester.view.devicePixelRatio;
      debugPrint(
        'CAMSTEAD_RESULT $prefix $o: ${size.width.round()}×'
        '${size.height.round()} '
        '${CsWindow.ofWidth(size.width).name}',
      );
      router.go(AppRoutes.cameras);
      await pumpFor(tester, const Duration(seconds: 2));
      await snap('${at}cameras');

      // A short window (a phone on its side) builds the tile further down.
      final living = find.byKey(const Key('camera.${DemoHub.livingId}'));
      await reveal(tester, living);
      await tap(living, 3500);
      await snap('${at}live');
      if (hold > 0) {
        debugPrint('CAMSTEAD_RESULT hold');
        await pumpFor(tester, const Duration(seconds: 1) * hold);
        await snap('${at}live_after_hold');
      }
      await tap(find.byKey(const Key('live.fullscreen')), 2500);
      await snap('${at}fullscreen');
      await tap(find.byKey(const Key('live.fullscreen')), 2000);
      // Tapping the button scrolled the page: its top bar back in view.
      tester
          .state<ScrollableState>(
            find
                .ancestor(
                  of: find.byKey(const Key('live.record')),
                  matching: find.byType(Scrollable),
                )
                .first,
          )
          .position
          .jumpTo(0);
      await pumpFor(tester, const Duration(milliseconds: 500));
      await back('live.close', 'live.back');

      // The list scrolled to the camera: its header (and the grid) back.
      tester
          .state<ScrollableState>(
            find
                .descendant(
                  of: find.byKey(const Key('cameras.list')),
                  matching: find.byType(Scrollable),
                )
                .first,
          )
          .position
          .jumpTo(0);
      await pumpFor(tester, const Duration(milliseconds: 500));
      await tap(find.byKey(const Key('cameras.grid')), 4000);
      await snap('${at}live_grid');
      await tap(find.byTooltip('Back').first, 1500);

      await tap(find.byKey(const Key('tab.history')), 2500);
      await snap('${at}history');
      await tap(
        find.byWidgetPredicate(
          (w) =>
              w.key is ValueKey<String> &&
              (w.key! as ValueKey<String>).value.startsWith('clip.0'),
        ),
        4000,
      );
      await snap('${at}clip');
      final closeClip = find.byKey(const Key('clip.close'));
      if (closeClip.evaluate().isNotEmpty) {
        await tap(closeClip, 1200);
      } else {
        // A pushed player has the AppBar's own back button.
        await tester.pageBack();
        await pumpFor(tester, const Duration(milliseconds: 1200));
      }

      await tap(find.byKey(const Key('tab.settings')), 2000);
      await snap('${at}settings');
      final two = CsListDetail.twoPanes(
        tester.element(find.byKey(const Key('settings.list'))),
      );
      await tap(find.byKey(const Key('settings.hub')), 2500);
      await snap('${at}hub');
      if (!two) {
        await tester.pageBack();
        await pumpFor(tester, const Duration(milliseconds: 1200));
      }
      await tap(find.byKey(const Key('tab.cameras')), 1500);
    }
    await SystemChrome.setPreferredOrientations(const []);
  });
}
