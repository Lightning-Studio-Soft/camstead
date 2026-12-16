import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Demo Home & Away: share this phone, add a weekend rule, then stop
/// sharing so the household (Sam is out) turns the hub to Away.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  testWidgets('demo home and away', (tester) async {
    await launchApp(tester);
    final sessions = GetIt.I<HubSessions>();
    final router = GetIt.I<GoRouter>();
    final themes = GetIt.I<ThemeCubit>();
    if (!sessions.isDemo) {
      router.go(AppRoutes.welcome);
      await tapOn(tester, find.byKey(const Key('welcome.demo')));
    }
    await waitFor(tester, find.byKey(const Key('cameras.mode')));
    for (final theme in ['lagoon', 'lagoon_night', 'sunrise']) {
      await themes.reset();
      await themes.selectTheme(theme);
      router.go(AppRoutes.settings);
      await waitFor(tester, find.byKey(const Key('settings.homeAway')));
      await shot(tester, '${theme}_01_settings');

      await tester.tap(find.byKey(const Key('settings.homeAway')));
      await waitFor(tester, find.byKey(const Key('homeAway.rule.0')));
      await pumpFor(tester, const Duration(seconds: 1));
      await shot(tester, '${theme}_02_home_away');

      final share = find.byKey(const Key('homeAway.share'));
      await tester.tap(share);
      await waitFor(tester, find.text('Pixel 9 · This device'));
      await pumpFor(tester, const Duration(milliseconds: 600));
      await shot(tester, '${theme}_03_sharing');

      await tester.tap(find.byKey(const Key('homeAway.addRule')));
      await waitFor(tester, find.byKey(const Key('rule.save')));
      await tester.tap(find.byKey(const Key('rule.mode.home')));
      // Weekends instead of weekdays.
      for (final d in ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun']) {
        await tester.tap(find.byKey(Key('rule.day.$d')));
      }
      await pumpFor(tester, const Duration(milliseconds: 600));
      await shot(tester, '${theme}_04_new_rule');

      await tester.tap(find.byKey(const Key('rule.save')));
      await waitFor(tester, find.byKey(const Key('homeAway.rule.2')));
      await pumpFor(tester, const Duration(seconds: 1));
      await shot(tester, '${theme}_05_rule_added');

      // Sam is out: when this phone stops sharing, everyone has left.
      await tester.tap(share);
      await waitFor(tester, find.text('Everyone left · Just now'));
      await pumpFor(tester, const Duration(milliseconds: 600));
      await shot(tester, '${theme}_06_everyone_left');

      // Put the demo back for the next theme.
      await tester.tap(find.byKey(const Key('homeAway.rule.2')));
      final delete = find.byKey(const Key('rule.delete'));
      await waitFor(tester, delete);
      await pumpFor(tester, const Duration(milliseconds: 800));
      await tester.ensureVisible(delete);
      await pumpFor(tester, const Duration(milliseconds: 300));
      await tester.tap(delete);
      await waitFor(
        tester,
        find.byKey(const Key('homeAway.rule.1')),
        onTimeout: () => fail('the rule list is gone'),
      );
      for (
        var i = 0;
        i < 50 &&
            find.byKey(const Key('homeAway.rule.2')).evaluate().isNotEmpty;
        i++
      ) {
        await pumpFor(tester, const Duration(milliseconds: 200));
      }
      expect(find.byKey(const Key('homeAway.rule.2')), findsNothing);
      await sessions.active!.setMode(HubMode.home);
      router.go(AppRoutes.settings);
      await pumpFor(tester, const Duration(seconds: 1));
    }
  });
}
