import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/core/push/push_service.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Doorbell rings and answering them (ADR 0023). First in demo mode (the
/// demo's Front Door has a speaker): the ring sheet, then Answer opens its
/// live view talking. Then with a real hub, invited as an admin, whose
/// camera is a test pattern (no speaker), through the hub's own helper with
/// real FCM. Driven by `docs/qa/2026-10-12-doorbell/doorbell_qa.sh`, which
/// presses the doorbell (the hub's dev console) each time the test prints
/// `CAMSTEAD_STEP <name>`, and taps Answer in the notification shade.
const pairUri = String.fromEnvironment('PAIR_URI');

void step(String s) => debugPrint('CAMSTEAD_STEP $s');
void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

/// The hub lets a camera ring once every 30 s (`camstead_core::ring`).
const spell = Duration(seconds: 33);

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'a doorbell rings, is answered, held back, quiet and muted',
    timeout: const Timeout(Duration(minutes: 15)),
    (tester) async {
      expect(pairUri, isNotEmpty, reason: 'PAIR_URI');
      await launchApp(tester, env: Env.fromDefines());
      if (GetIt.I<HubSessions>().hasHub) {
        await GetIt.I<HubSessions>().forgetAll();
        await launchApp(tester, env: Env.fromDefines());
      }
      final sessions = GetIt.I<HubSessions>();
      final router = GetIt.I<GoRouter>();
      final sheet = find.byKey(const Key('ring.sheet'));

      bool talking() {
        final name = find.byKey(const Key('live.name'));
        if (name.evaluate().isEmpty) return false;
        return tester.element(name).read<LiveCubit>().state.talking;
      }

      Future<void> leaveLive() async {
        await scrollToTop(tester);
        await tester.tap(find.byKey(const Key('live.back')));
        await pumpFor(tester, const Duration(seconds: 2));
      }

      // 1. Demo: the ring sheet, Answer, talking.
      await enterDemo(tester);
      final demo = sessions.active! as FakeHubRepository..ring();
      await waitFor(tester, sheet);
      await shot(tester, 'doorbell_01_sheet');
      await tester.tap(find.byKey(const Key('ring.answer')));
      await waitFor(tester, find.byKey(const Key('live.name')));
      await waitUntil(tester, 'talking', talking);
      await shot(tester, 'doorbell_02_answered_talking');
      result('demo: Answer opened Front Door, talking');
      await leaveLive();
      demo.ring(quiet: true);
      await waitFor(tester, find.byKey(const Key('ring.quiet')));
      await shot(tester, 'doorbell_03_sheet_quiet');
      await tester.tap(find.byKey(const Key('ring.dismiss')));
      await pumpFor(tester, const Duration(seconds: 1));
      expect(sheet, findsNothing);
      result('demo: a quiet ring says so; Dismiss sends it away');
      await sessions.leaveDemo();
      await pumpFor(tester, const Duration(seconds: 1));

      // 2. A real hub.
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
      await tester.tap(find.byKey(const Key('pair.open')));
      await pumpFor(tester, const Duration(seconds: 2));
      final hub = sessions.require;
      result('paired as ${hub.role.name}');
      final push = GetIt.I<PushService>();
      final started = DateTime.now();
      while (push.registeredWith == null) {
        expect(
          DateTime.now().difference(started),
          lessThan(const Duration(seconds: 90)),
        );
        await pumpFor(tester, const Duration(milliseconds: 500));
      }
      result('registered for push (${push.registeredWith})');
      final mode = (await hub.mode()).valueOrNull?.mode;
      final camera = (await hub.cameras()).valueOrNull!.single;

      // What reaches this phone: rings on the live updates, shown alerts.
      var rings = 0;
      var alerts = 0;
      var lastRing = DateTime.now();
      final subs = [
        hub.updates.listen((u) {
          if (u is RingArrived) {
            rings++;
            lastRing = DateTime.now();
          }
        }),
        push.received.listen((shown) {
          if (shown) alerts++;
        }),
      ];
      final notifications = push.delivery.notifications;
      Future<void> nextSpell() async {
        final wait = lastRing.add(spell).difference(DateTime.now());
        if (wait > Duration.zero) await pumpFor(tester, wait);
      }

      // 2a. In the background: the alert, with Answer and Dismiss; Answer
      // opens the camera (the script taps it in the shade).
      step('answer');
      await waitFor(
        tester,
        find.byKey(const Key('live.name')),
        timeout: const Duration(seconds: 90),
      );
      // The ring came before (the app was in the background).
      lastRing = DateTime.now();
      await waitUntil(
        tester,
        'the camera',
        () =>
            tester.widget<Text>(find.byKey(const Key('live.name'))).data ==
            camera.name,
      );
      await pumpFor(tester, const Duration(milliseconds: 300));
      await shot(tester, 'doorbell_05_answered_from_alert');
      result(
        'in ${mode?.name ?? 'home'} mode, from the background: Answer opened '
        '${camera.name}; no speaker, so it says so',
      );
      expect(sheet, findsNothing, reason: 'answered: the sheet went too');
      await leaveLive();
      await notifications.cancelAll();

      // 2b. With the app open: the ring sheet and the alert; the sheet's
      // Answer clears the alert.
      await nextSpell();
      rings = 0;
      alerts = 0;
      step('sheet');
      await waitFor(tester, sheet, timeout: const Duration(seconds: 20));
      await waitUntil(tester, 'the alert', () => alerts > 0);
      await shot(tester, 'doorbell_06_sheet_real_hub');
      final shown = await notifications.getActiveNotifications();
      final ring = shown.firstWhere((n) => n.channelId == RingAlerts.channel);
      result(
        'open app: the ring sheet, and "${ring.title} · ${ring.body}" on the '
        '${ring.channelId} channel',
      );
      await tester.tap(find.byKey(const Key('ring.answer')));
      await waitFor(tester, find.byKey(const Key('live.name')));
      await pumpFor(tester, const Duration(seconds: 1));
      final left = await notifications.getActiveNotifications();
      expect(left.where((n) => n.id == ring.id), isEmpty);
      result("the sheet's Answer opened ${camera.name} and cleared the alert");
      await leaveLive();

      // 2c. Pressed 5 times in 10 s: one ring.
      await nextSpell();
      rings = 0;
      alerts = 0;
      step('presses');
      await pumpFor(tester, const Duration(seconds: 20));
      expect((rings, alerts), (1, 1));
      result('5 presses in 10 s: $rings ring, $alerts alert');
      if (sheet.evaluate().isNotEmpty) {
        await tester.tap(find.byKey(const Key('ring.dismiss')));
        await pumpFor(tester, const Duration(seconds: 1));
      }
      await notifications.cancelAll();

      // 2d. Quiet hours around now: the ring comes, quietly.
      final zone = await GetIt.I<LocalTimeZone>().name();
      final now = DateTime.now();
      String hm(DateTime t) =>
          '${t.hour.toString().padLeft(2, '0')}:'
          '${t.minute.toString().padLeft(2, '0')}';
      final quiet = GuestHours(
        days: Weekday.values,
        start: hm(now.subtract(const Duration(hours: 1))),
        end: hm(now.add(const Duration(hours: 1))),
        timeZone: zone,
      );
      final current = (await hub.notificationSettings()).valueOrNull!;
      expect(
        (await hub.setNotificationSettings(current.copyWith(quietHours: quiet)))
            .isOk,
        isTrue,
      );
      await nextSpell();
      rings = 0;
      alerts = 0;
      step('quiet');
      await waitFor(tester, find.byKey(const Key('ring.quiet')));
      await waitUntil(tester, 'the quiet alert', () => alerts > 0);
      await shot(tester, 'doorbell_07_quiet_real_hub');
      result('quiet hours ${quiet.start}–${quiet.end} ($zone): a quiet ring');
      await tester.tap(find.byKey(const Key('ring.dismiss')));
      await pumpFor(tester, const Duration(seconds: 1));
      await notifications.cancelAll();

      // 2e. The camera muted: nothing.
      expect(
        (await hub.setNotificationSettings(
          NotificationSettings(mutedCameras: [camera.id]),
        )).isOk,
        isTrue,
      );
      await nextSpell();
      rings = 0;
      alerts = 0;
      step('muted');
      // The hub still counts it as a ring (no phone wanted it).
      lastRing = DateTime.now().add(const Duration(seconds: 2));
      await pumpFor(tester, const Duration(seconds: 15));
      expect((rings, alerts), (0, 0));
      expect(sheet, findsNothing);
      result('muted camera: no ring, no alert');

      // 2f. Dismiss in the shade (the app in the background): the alert
      // goes, nothing opens. The script brings the app back.
      expect(
        (await hub.setNotificationSettings(const NotificationSettings())).isOk,
        isTrue,
      );
      await notifications.cancelAll();
      await nextSpell();
      step('dismiss');
      await pumpFor(tester, const Duration(seconds: 25));
      final after = await notifications.getActiveNotifications();
      expect(after.where((n) => n.channelId == RingAlerts.channel), isEmpty);
      expect(find.byKey(const Key('live.name')), findsNothing);
      result('Dismiss in the shade: the alert went, nothing opened');

      // As it was.
      for (final s in subs) {
        await s.cancel();
      }
      result('DOORBELL_DONE');
    },
  );
}
