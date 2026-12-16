import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/push/push_service.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/alerts/alerts_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Notification controls and alert pictures (ADR 0019) with a real hub: this
/// phone, invited as an admin, gets alerts through the hub's own helper
/// (FCM), with the event's picture, and none for a muted camera or in quiet
/// hours. Driven by `docs/qa/2026-10-12-alert-pictures/alert_pictures_qa.sh`,
/// which makes the camera (a test pattern) see a person, with a demo picture,
/// each time the test prints `CAMSTEAD_STEP <name>`.
const pairUri = String.fromEnvironment('PAIR_URI');

void step(String s) => debugPrint('CAMSTEAD_STEP $s');
void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'alerts bring their picture and follow what this phone asked for',
    timeout: const Timeout(Duration(minutes: 10)),
    (tester) async {
      expect(pairUri, isNotEmpty, reason: 'PAIR_URI');
      await launchApp(tester, env: Env.fromDefines());
      if (GetIt.I<HubSessions>().hasHub) {
        await GetIt.I<HubSessions>().forgetAll();
        await launchApp(tester, env: Env.fromDefines());
      }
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
      expect((await hub.setMode(HubMode.away)).isOk, isTrue);
      final camera = (await hub.cameras()).valueOrNull!.single;

      unawaited(router.push(AlertsPaths.alerts));
      await waitFor(tester, find.byKey(const Key('alerts.list')));
      await pumpFor(tester, const Duration(seconds: 1));
      await shot(tester, 'pictures_01_notifications');

      /// The script makes the camera see a person: true when this phone
      /// showed an alert within 25 s.
      Future<bool> person(String name) async {
        final shown = push.received
            .firstWhere((s) => s)
            .timeout(const Duration(seconds: 25), onTimeout: () => false);
        step(name);
        final got = await shown;
        await pumpFor(tester, const Duration(seconds: 1));
        return got;
      }

      Future<void> clear() async {
        await push.delivery.notifications.cancelAll();
        // The camera's person ends after 6 s: the next one is a new event.
        await pumpFor(tester, const Duration(seconds: 8));
      }

      // 1. A person: the alert, then the same alert with its picture.
      expect(await person('picture'), isTrue);
      final active = await push.delivery.notifications.getActiveNotifications();
      expect(active.map((n) => n.body), contains(camera.name));
      result('alert: "${active.first.title} · ${active.first.body}"');
      step('shade');
      await pumpFor(tester, const Duration(seconds: 8));
      await clear();

      // 2. The camera muted: no alert.
      await tester.tap(find.byKey(Key('alerts.camera.${camera.id}')));
      await pumpFor(tester, const Duration(seconds: 2));
      await shot(tester, 'pictures_03_muted');
      expect(await person('muted'), isFalse);
      result('muted camera: no alert');
      await tester.tap(find.byKey(Key('alerts.camera.${camera.id}')));
      await pumpFor(tester, const Duration(seconds: 2));
      await clear();

      // 3. Quiet hours around now, in this phone's time zone: no alert.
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
      expect(await person('quiet'), isFalse);
      result('quiet hours ${quiet.start}–${quiet.end} ($zone): no alert');
      await clear();

      // 4. Pictures off: the alert, with nothing left at the helper (the
      // script checks).
      expect(
        (await hub.setNotificationSettings(
          current.copyWith(clearQuietHours: true, pictures: false),
        )).isOk,
        isTrue,
      );
      expect(await person('words'), isTrue);
      result('pictures off: the alert in words only');
      await clear();

      // As it was: every alert, with pictures; back home.
      await hub.setNotificationSettings(const NotificationSettings());
      await hub.setMode(HubMode.home);
      result('ALERT_PICTURES_DONE');
    },
  );
}
