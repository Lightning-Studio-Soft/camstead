import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/push/push_service.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// "Away alerts" (ADR 0018): "Phone only" with a Reolink camera
/// (`CAM_PASS` of `CAM_USER`, default admin; `CAM_HOST`, the camera address), push
/// through FCM (`ENABLE_PUSH`) and
/// Camstead cloud at `RENDEZVOUS_URL`. The camera posts its own alerts to
/// the cloud, which pushes them to this phone. At ALERTS_READY the host
/// (docs/qa/2026-10-11-away-alerts/away_alerts_qa.sh) posts an alert to the
/// camera's channel as the camera would; the phone must show it.
const _host = String.fromEnvironment('CAM_HOST');
const _password = String.fromEnvironment('CAM_PASS');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('away alerts reach this phone through the cloud', (tester) async {
    expect(_host, isNotEmpty, reason: 'CAM_HOST: the camera address');
    expect(_password, isNotEmpty, reason: 'CAM_PASS');
    await launchApp(tester, env: Env.fromDefines());
    // A clean start. Relaunching registers new instances: read them after.
    if (GetIt.I<PhoneHub>().hubId != null || GetIt.I<HubSessions>().hasHub) {
      await GetIt.I<HubSessions>().forgetAll();
      await GetIt.I<PhoneHub>().erase();
      await launchApp(tester, env: Env.fromDefines());
    }
    final sessions = GetIt.I<HubSessions>();

    // This phone only, with the camera.
    await waitFor(tester, find.byKey(const Key('welcome.start')));
    await tester.tap(find.byKey(const Key('welcome.start')));
    await waitFor(tester, find.byKey(const Key('add.address')));
    await tester.enterText(find.byKey(const Key('add.address')), _host);
    await tester.tap(find.byKey(const Key('add.useAddress')));
    if (!await addedOnFactoryLogin(tester)) {
      await submitCameraLogin(tester, password: _password);
    }
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 60),
    );
    await tester.tap(find.byKey(const Key('add.done')));
    await pumpFor(tester, const Duration(seconds: 2));

    // The phone registers for push with its own hub.
    final push = GetIt.I<PushService>();
    final registered = Stopwatch()..start();
    while (push.registeredWith == null) {
      expect(registered.elapsed, lessThan(const Duration(seconds: 90)));
      await pumpFor(tester, const Duration(milliseconds: 500));
    }
    result('registered for push (${push.registeredWith})');

    // Settings → Hub → Away alerts.
    unawaited(GetIt.I<GoRouter>().push(SettingsPaths.hub));
    await waitFor(tester, find.byKey(const Key('hub.awayAlerts')));
    await pumpFor(tester, const Duration(seconds: 1));
    await shot(tester, 'alerts_01_off');
    await tester.tap(find.byKey(const Key('hub.awayAlerts')));
    await waitFor(tester, find.byKey(const Key('hub.confirmAwayAlerts')));
    await shot(tester, 'alerts_02_confirm');
    final turning = DateTime.now();
    await tester.tap(find.byKey(const Key('hub.confirmAwayAlerts')));
    await waitFor(
      tester,
      find.text('Away alerts are on'),
      timeout: const Duration(seconds: 90),
    );
    result(
      'on in ${DateTime.now().difference(turning).inMilliseconds} ms '
      '(a channel per camera on the cloud)',
    );
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'alerts_03_on_home');

    // Away: the camera's webhook is set, after its test reached the cloud.
    final hub = sessions.require;
    final away = DateTime.now();
    expect((await hub.setMode(HubMode.away)).isOk, isTrue);
    late CloudAlerts status;
    while (true) {
      status = (await hub.cloudAlerts()).valueOrNull!;
      if (status.cameras.isNotEmpty &&
          status.cameras.every((c) => c.state == CloudAlertState.armed)) {
        break;
      }
      expect(
        DateTime.now().difference(away),
        lessThan(const Duration(seconds: 90)),
      );
      await pumpFor(tester, const Duration(seconds: 1));
    }
    result(
      'armed in ${DateTime.now().difference(away).inMilliseconds} ms: '
      "the camera's own test reached the cloud",
    );

    // The host posts an alert as the camera would.
    final received = push.received
        .firstWhere((shown) => shown)
        .timeout(const Duration(seconds: 120));
    result('ALERTS_READY');
    expect(await received, isTrue);
    final active = await push.delivery.notifications.getActiveNotifications();
    final shown = active.where(
      (n) => n.title?.endsWith(' saw someone') ?? false,
    );
    expect(shown, isNotEmpty, reason: active.map((n) => n.title).join(', '));
    result('the phone shows "${shown.first.title} · ${shown.first.body}"');
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'alerts_04_notification');
    for (final n in active) {
      if (n.id != null) await push.delivery.notifications.cancel(id: n.id!);
    }

    // Home: quiet again. Then off: the channels close.
    expect((await hub.setMode(HubMode.home)).isOk, isTrue);
    final home = DateTime.now();
    while (!(await hub.cloudAlerts()).valueOrNull!.cameras.every(
      (c) => c.state == CloudAlertState.home,
    )) {
      expect(
        DateTime.now().difference(home),
        lessThan(const Duration(seconds: 60)),
      );
      await pumpFor(tester, const Duration(seconds: 1));
    }
    result("home: the camera's webhook is cleared");
    final off = await hub.setCloudAlerts(enabled: false);
    expect(off.valueOrNull?.enabled, isFalse);
    result('off: the channels are closed');
  });
}

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');
