import 'dart:io';

import 'package:camstead/bootstrap.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/di/core_module.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/push/push_service.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/events/presentation/screens/event_detail_screen.dart';
import 'package:camstead/features/lock/presentation/cubit/app_lock_cubit.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:firebase_messaging/firebase_messaging.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:integration_test/integration_test.dart';
import 'package:path_provider/path_provider.dart';

/// iOS push through APNs (with or without FCM) with a dedicated QA hub
/// (devices named "Push QA"), on an Apple silicon Simulator. The
/// notification extension decrypts and writes each alert. The host
/// (docs/qa/2026-10-11-ios-push/push_ios_qa.sh) sends one at each marker:
///  - PUSH_QA_READY: with the app open, the alert shows over it;
///  - PUSH_QA_BACKGROUND: the host puts the app in the background, sends
///    another and taps its alert (a UI test: allow/AllowNotifications), which
///    opens the app on that event.
/// Tokens and keys never enter logs.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  testWidgets('FCM encrypted event shows on iOS, written by the extension', (
    tester,
  ) async {
    await GetIt.I.reset();
    final app = await prepareApp(
      Env(
        name: 'push-qa',
        devMenu: true,
        demoLiveEvents: false,
        pushEnabled: true,
        firebaseIos: Env.fromDefines().firebaseIos,
      ),
      overrides: CoreOverrides(
        deviceIdentity: DeviceIdentity(
          secrets: SecureSecretStore(),
          deviceName: () async => 'Push QA',
        ),
      ),
    );
    await tester.pumpWidget(app);
    final paired = await GetIt.I<PairingRepository>().pair(
      PairLink.parse(const String.fromEnvironment('PAIR_URI')),
    );
    expect(paired.isOk, isTrue, reason: '${paired.failureOrNull}');
    final hub = GetIt.I<HubSessions>().require;
    final identity = paired.valueOrNull!;
    final notifications = FlutterLocalNotificationsPlugin();
    await notifications.cancelAll();
    addTearDown(() async {
      await notifications.cancelAll();
      await hub.registerPush(const PushRegistration());
      await hub.removeDevice(identity.deviceId);
      await GetIt.I<HubSessions>().forget(identity.id);
    });
    final push = GetIt.I<PushService>();
    // PICTURES: the host's alerts name a picture (ADR 0019). iOS adds one
    // only with "Hide pictures on the lock screen" off.
    if (const bool.fromEnvironment('PICTURES')) {
      final lock = GetIt.I<AppLockCubit>();
      await lock.load();
      await lock.setHidePictures(on: false);
      addTearDown(() => lock.setHidePictures(on: true));
      debugPrint('CAMSTEAD_RESULT pictures shown on the lock screen');
    }

    // Registered with the hub (needs permission, APNs, then FCM).
    final wait = Stopwatch()..start();
    while (push.registeredWith == null) {
      expect(wait.elapsed, lessThan(const Duration(seconds: 90)));
      await Future<void>.delayed(const Duration(milliseconds: 500));
    }
    debugPrint('CAMSTEAD_RESULT registered with the hub through FCM');
    // For the host's straight-to-APNs path: the phone's APNs token, in the
    // app's own container (never a log).
    final apns = await FirebaseMessaging.instance.getAPNSToken();
    final tokenFile = File(
      '${(await getApplicationDocumentsDirectory()).path}/push_qa_apns_token',
    );
    if (apns != null) await tokenFile.writeAsString(apns);
    addTearDown(() async {
      if (tokenFile.existsSync()) await tokenFile.delete();
    });

    Future<ActiveNotification> delivered() async {
      final until = DateTime.now().add(const Duration(seconds: 90));
      while (DateTime.now().isBefore(until)) {
        final active = await notifications.getActiveNotifications();
        final ours = active.where((n) => n.body == 'Test camera');
        if (ours.isNotEmpty) return ours.first;
        await Future<void>.delayed(const Duration(milliseconds: 500));
      }
      fail('no alert from the extension');
    }

    final received = push.received
        .firstWhere((shown) => shown)
        .timeout(const Duration(seconds: 90));
    debugPrint('CAMSTEAD_RESULT PUSH_QA_READY');
    expect(await received, isTrue);
    final foreground = await delivered();
    expect(foreground.title, endsWith(' saw someone'));
    expect(foreground.groupKey, startsWith('${identity.id}:'));
    debugPrint(
      'CAMSTEAD_RESULT foreground: the extension wrote '
      '"${foreground.title} · ${foreground.body}"',
    );
    await notifications.cancelAll();

    // The host sends the app to the background, sends one more and brings
    // it back.
    var resumed = false;
    var paused = false;
    final observer = _Lifecycle((state) {
      if (state == AppLifecycleState.paused) paused = true;
      if (paused && state == AppLifecycleState.resumed) resumed = true;
    });
    WidgetsBinding.instance.addObserver(observer);
    addTearDown(() => WidgetsBinding.instance.removeObserver(observer));
    debugPrint('CAMSTEAD_RESULT PUSH_QA_BACKGROUND');
    final back = Stopwatch()..start();
    while (!resumed) {
      expect(back.elapsed, lessThan(const Duration(seconds: 180)));
      await Future<void>.delayed(const Duration(milliseconds: 500));
    }
    // The tap gives back the encrypted message; the app opens its event.
    final opening = Stopwatch()..start();
    while (find.byType(EventDetailScreen).evaluate().isEmpty) {
      expect(opening.elapsed, lessThan(const Duration(seconds: 30)));
      await tester.pump(const Duration(milliseconds: 500));
    }
    final opened = tester
        .widget<EventDetailScreen>(find.byType(EventDetailScreen))
        .args;
    expect(opened.event.kind, Detection.person);
    expect(opened.heroScope, 'push');
    debugPrint(
      'CAMSTEAD_RESULT background: a tap on the alert opened its event '
      '(${opened.event.kind})',
    );
    expect(GetIt.I<HubSessions>().activeHub?.id, identity.id);
    // The host captures it.
    for (var i = 0; i < 12; i++) {
      await tester.pump(const Duration(milliseconds: 500));
    }
  });
}

class _Lifecycle with WidgetsBindingObserver {
  _Lifecycle(this.onChange);
  final void Function(AppLifecycleState) onChange;
  @override
  void didChangeAppLifecycleState(AppLifecycleState state) => onChange(state);
}
