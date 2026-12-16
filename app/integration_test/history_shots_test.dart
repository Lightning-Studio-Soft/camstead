import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// QA screenshots of History and the clip player in demo mode, once per
/// theme in SHOT_THEMES (the first theme also gets the extras: rename,
/// delete, a filter, a clip recording live). Run through
/// tool/capture_shots.sh: `make screenshots SHOT_TARGET=…history_shots_test.dart`.
const themes = String.fromEnvironment(
  'SHOT_THEMES',
  defaultValue: 'lagoon,lagoon_night,sunrise',
);

/// Clip cards (keyed by the clip id; demo ids start with 0).
final Finder clipCards = find.byWidgetPredicate(
  (w) =>
      w.key is ValueKey<String> &&
      (w.key! as ValueKey<String>).value.startsWith('clip.0'),
);

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('history screenshots', (tester) async {
    await launchApp(tester);
    final router = GetIt.I<GoRouter>();
    final sessions = GetIt.I<HubSessions>();
    final cubit = GetIt.I<ThemeCubit>();
    Future<void> tap(Finder f, [int ms = 1200]) async {
      await tester.tap(f.first);
      await pumpFor(tester, Duration(milliseconds: ms));
    }

    final list = themes.split(',');
    for (final theme in list) {
      final extras = theme == list.first;
      await cubit.reset();
      await cubit.selectTheme(theme);
      // A fresh demo hub for each theme (nothing saved yet).
      if (sessions.isDemo) await sessions.leaveDemo();
      router.go(AppRoutes.welcome);
      await tapOn(tester, find.byKey(const Key('welcome.demo')));
      await pumpFor(tester, const Duration(milliseconds: 900));
      await waitFor(
        tester,
        find.byKey(const Key('camera.${DemoHub.livingId}')),
      );

      await tap(find.byKey(const Key('tab.history')), 2500);
      await shot(tester, '${theme}_01_history');

      // The newest clip: it downloads, then plays.
      await tap(clipCards, 150);
      await shot(
        tester,
        '${theme}_02_clip_loading',
        before: const Duration(milliseconds: 250),
      );
      await waitFor(tester, find.byKey(const Key('clip.scrubber')));
      await pumpFor(tester, const Duration(seconds: 3));
      await shot(tester, '${theme}_03_clip_player');

      await tap(find.byKey(const Key('clip.save')), 900);
      await shot(tester, '${theme}_04_saved_toast');
      await pumpFor(tester, const Duration(seconds: 3));

      await tap(find.byKey(const Key('clip.trim')), 1500);
      final range = tester.getRect(find.byKey(const Key('trim.range')));
      await tester.dragFrom(
        Offset(range.left + 10, range.center.dy),
        Offset(range.width * 0.2, 0),
      );
      await pumpFor(tester, const Duration(milliseconds: 600));
      await tester.dragFrom(
        Offset(range.right - 10, range.center.dy),
        Offset(-range.width * 0.25, 0),
      );
      await pumpFor(tester, const Duration(milliseconds: 900));
      await shot(tester, '${theme}_05_trim');
      await tap(find.byKey(const Key('trim.save')), 2500);
      await shot(tester, '${theme}_06_trimmed_toast');
      await pumpFor(tester, const Duration(seconds: 3));

      if (extras) {
        await tap(find.byKey(const Key('clip.rename')), 1200);
        await tester.enterText(
          find.byKey(const Key('clip.renameField')),
          'Package delivered',
        );
        await pumpFor(tester, const Duration(milliseconds: 600));
        await shot(tester, '${theme}_07_rename');
        await tap(find.byKey(const Key('clip.renameSave')), 2000);
        await tap(find.byKey(const Key('clip.delete')), 1200);
        await shot(tester, '${theme}_08_delete_confirm');
        await tester.tapAt(const Offset(20, 120));
        await pumpFor(tester, const Duration(seconds: 1));
      }

      await tester.pageBack();
      await pumpFor(tester, const Duration(seconds: 2));
      await tap(find.text('Saved'), 2500);
      await shot(tester, '${theme}_09_saved');
      await tap(find.text('All'), 2500);

      if (extras) {
        await tap(find.byKey(const Key('history.filter.people')), 2500);
        await shot(tester, '${theme}_10_filter_people');
        await tap(find.byKey(const Key('history.filter.all')), 2500);
        // A detection now: its clip slides in, recording.
        (sessions.require as FakeHubRepository).inventEvent(
          cameraId: DemoHub.doorId,
          kind: 'person',
        );
        await pumpFor(tester, const Duration(milliseconds: 1800));
        await shot(tester, '${theme}_11_recording');
      }
      router.go(AppRoutes.cameras);
      await pumpFor(tester, const Duration(seconds: 1));
    }
    await cubit.reset();
  });
}
