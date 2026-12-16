import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Phase 2c with a real hub (ADR 0009): this phone is a viewer invited to
/// the "Outside" group. It sees only that camera, can't control it, and
/// loses it the moment the owner takes it out of the group; then the owner
/// removes the phone. Driven by `docs/qa/2026-10-09-sharing/sharing_qa.sh`,
/// which plays the owner over the hub API when the test prints
/// `CAMSTEAD_STEP <ungroup|remove>`. The cameras are test patterns.
const pairUri = String.fromEnvironment('PAIR_URI');

void step(String s) => debugPrint('CAMSTEAD_STEP $s');
void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

Future<Duration> until(
  WidgetTester tester,
  String what,
  bool Function() done, {
  Duration timeout = const Duration(seconds: 30),
}) async {
  final start = DateTime.now();
  while (!done()) {
    if (DateTime.now().difference(start) > timeout) fail('timed out: $what');
    await pumpFor(tester, const Duration(milliseconds: 200));
  }
  return DateTime.now().difference(start);
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'an invited viewer sees only its group and loses it when revoked',
    timeout: const Timeout(Duration(minutes: 8)),
    (tester) async {
      await launchApp(tester);
      final sessions = GetIt.I<HubSessions>();
      final router = GetIt.I<GoRouter>();
      if (sessions.isDemo) await sessions.leaveDemo();
      router.go(AppRoutes.pair);
      await waitFor(tester, find.byKey(const Key('pair.paste')));
      await tester.tap(find.byKey(const Key('pair.paste')));
      await waitFor(tester, find.byKey(const Key('pair.link')));
      await tester.enterText(find.byKey(const Key('pair.link')), pairUri);
      await tester.tap(find.byKey(const Key('pair.submit')));
      await waitFor(
        tester,
        find.byKey(const Key('pair.open')),
        timeout: const Duration(seconds: 40),
      );
      final repo = sessions.require;
      expect(repo.role, HubRole.viewer, reason: 'what the invite gives');
      result('paired with the invite as ${repo.role.name}');

      // 1. Only the Outside camera, in its section; no Home/Away, no add.
      await tester.tap(find.byKey(const Key('pair.open')));
      await waitFor(
        tester,
        find.textContaining('Front'),
        timeout: const Duration(seconds: 30),
      );
      await pumpFor(tester, const Duration(seconds: 2));
      expect(find.byKey(const Key('cameras.section.Outside')), findsOneWidget);
      expect(find.textContaining('Garage'), findsNothing);
      expect(find.byKey(const Key('cameras.mode')), findsNothing);
      expect(find.byKey(const Key('cameras.add')), findsNothing);
      final listed = (await repo.cameras()).valueOrNull!;
      expect(listed.map((c) => c.name), ['Front'], reason: 'the hub filters');
      result('the viewer sees ${listed.map((c) => c.name).join(', ')} only');
      await shot(tester, 'sharing_01_grid');

      // 2. Settings → Hub: a viewer, no invite, only this phone.
      router.go(AppRoutes.settings);
      await pumpFor(tester, const Duration(milliseconds: 500));
      unawaited(router.push(SettingsPaths.hub));
      await waitFor(tester, find.text('Viewer'));
      await pumpFor(tester, const Duration(seconds: 1));
      expect(find.byKey(const Key('hub.invite')), findsNothing);
      await shot(tester, 'sharing_02_hub');
      router.go(AppRoutes.cameras);
      await pumpFor(tester, const Duration(seconds: 1));

      // 3. Live view: watching only.
      await tester.tap(find.textContaining('Front').first);
      await waitFor(
        tester,
        find.text('Live · Standard'),
        timeout: const Duration(seconds: 45),
      );
      expect(find.byKey(const Key('live.record')), findsNothing);
      expect(find.byKey(const Key('live.joystick')), findsNothing);
      expect(find.byKey(const Key('live.siren')), findsNothing);
      await shot(tester, 'sharing_03_live');

      // 4. The owner takes Front out of the group: gone at once.
      step('ungroup');
      final gone = await until(tester, 'Front leaves the grid', () {
        return find.text('Live · Standard').evaluate().isEmpty;
      });
      result('live video stopped ${gone.inMilliseconds} ms after the revoke');
      await tester.tap(find.byKey(const Key('live.back')).hitTestable());
      final empty = await until(
        tester,
        'the grid is empty',
        () =>
            find.textContaining('No cameras yet').evaluate().isNotEmpty &&
            find.byKey(const Key('live.name')).evaluate().isEmpty,
      );
      expect(find.textContaining('Front'), findsNothing);
      expect((await repo.cameras()).valueOrNull, isEmpty);
      result('grid empty ${empty.inMilliseconds} ms later');
      await shot(tester, 'sharing_04_revoked');

      // 5. The owner removes this phone: the app forgets the hub.
      step('remove');
      final removed = await until(
        tester,
        'back to Welcome',
        () => find.byKey(const Key('welcome.pair')).evaluate().isNotEmpty,
        timeout: const Duration(seconds: 60),
      );
      expect(repo.link, HubLink.unauthorized);
      result('removed: Welcome after ${removed.inMilliseconds} ms');
      await shot(tester, 'sharing_05_removed');
      step('done');
    },
  );
}
