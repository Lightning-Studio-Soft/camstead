import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:ui' show channelBuffers;

import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/push/alert_actions.dart';
import 'package:camstead/core/push/alert_launch.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/core/push/push_service.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:firebase_messaging/firebase_messaging.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../hub/real_hub_repository_test.dart' show home;
import 'push_service_test.dart' show pushClock;

Map<String, dynamic> fixture(String name) => (jsonDecode(
  File('../contracts/fixtures/push/$name.json').readAsStringSync(),
) as Map).cast<String, dynamic>();

/// The alert that started the app: what the platform says, and the launch
/// screen that waits for its page.
void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
  const localNotifications = MethodChannel(
    'dexterous.com/flutter/local_notifications',
  );

  group('what started the app', () {
    test('iOS: the push and the button tapped', () async {
      addTearDown(PlatformCaps.debugOverride(const PlatformCaps(AppOs.ios)));
      addTearDown(
        () => messenger.setMockMethodCallHandler(alertActionsChannel, null),
      );
      Object? answer = {'v': '1', 'ciphertext': 'abc', 'action': 'ring.answer'};
      final asked = <String>[];
      messenger.setMockMethodCallHandler(alertActionsChannel, (call) async {
        asked.add(call.method);
        return answer;
      });
      final launch = await AlertLaunch.ask();
      expect(asked, ['launch']);
      expect(launch!.action, 'ring.answer');
      expect(launch.isFor({'v': '1', 'ciphertext': 'abc'}), isTrue);
      expect(launch.isFor({'v': '1', 'ciphertext': 'other'}), isFalse);
      expect(launch.isFor({}), isFalse);

      answer = null;
      expect(await AlertLaunch.ask(), isNull);
    });

    test('Android: the payload and the button tapped', () async {
      addTearDown(
        PlatformCaps.debugOverride(const PlatformCaps(AppOs.android)),
      );
      AndroidFlutterLocalNotificationsPlugin.registerWith();
      addTearDown(
        () => messenger.setMockMethodCallHandler(localNotifications, null),
      );
      var launched = true;
      messenger.setMockMethodCallHandler(
        localNotifications,
        (call) async => {
          'notificationLaunchedApp': launched,
          'notificationResponse': {
            'notificationId': 1,
            'actionId': 'ring.answer',
            'payload': '{}',
            'notificationResponseType': 1,
          },
        },
      );
      final launch = await AlertLaunch.ask();
      expect(launch!.payload, '{}');
      expect(launch.action, 'ring.answer');

      launched = false;
      expect(await AlertLaunch.ask(), isNull);
    });

    test('nothing answers: an ordinary start', () async {
      addTearDown(PlatformCaps.debugOverride(const PlatformCaps(AppOs.ios)));
      expect(await AlertLaunch.ask(), isNull);
    });
  });

  group('the same tap, reported later', () {
    final alert = fixture('event');
    final ring = fixture('ring');
    Map<String, dynamic> push(Map<String, dynamic> f) => {
      'v': '1',
      'ciphertext': f['ciphertext'],
    };

    late List<PushOpen> opened;

    Future<PushService> service(AlertLaunch? launch) async {
      SharedPreferences.setMockInitialValues({});
      final secrets = MemorySecretStore();
      await secrets.write(PushCipher.seedKey, alert['deviceSeed'] as String);
      final db = AppDatabase.memory();
      final store = HubStore(dao: db.hubsDao, secrets: secrets);
      await store.save(home, 'token');
      final sessions = HubSessions(
        store: store,
        prefs: await LocalPrefs.open(),
        open: (
          hub,
          token, {
          required onAddressChanged,
          required onUnauthorized,
          required onReachChanged,
        }) => FakeHubRepository(clock: pushClock),
        openDemo: () => FakeHubRepository(clock: pushClock),
      );
      opened = [];
      final s = PushService(
        sessions: sessions,
        store: store,
        cipher: PushCipher(secrets, clock: pushClock),
        openHub: (_, _) => FakeHubRepository(clock: pushClock),
        onTap: opened.add,
        launch: launch,
      );
      addTearDown(() async {
        await s.dispose();
        sessions.dispose();
        await db.close();
      });
      return s;
    }

    test('opens once; another alert opens as always', () async {
      final s = await service(
        AlertLaunch(push: push(ring), action: RingAlerts.answer),
      );
      expect(await s.opensAtLaunch(), isA<AnswerRing>());
      await s.tapped(
        RemoteMessage(data: push(ring), actionIdentifier: RingAlerts.answer),
      );
      expect(opened, isEmpty);
      await s.tapped(RemoteMessage(data: push(alert)));
      expect(opened.single, isA<OpenEvent>());
    });

    test('"Alert settings" opens once', () async {
      final s = await service(
        AlertLaunch(push: push(alert), action: EventAlerts.settings),
      );
      expect(await s.opensAtLaunch(), isA<OpenCameraAlerts>());
      await s.openAlertSettings(push(alert));
      expect(opened, isEmpty);
    });

    test('no alert started the app: taps open as always', () async {
      final s = await service(null);
      expect(await s.opensAtLaunch(), isNull);
      await s.tapped(RemoteMessage(data: push(ring)));
      expect(opened.single, isA<AnswerRing>());
    });

    test('a button iOS reports before Firebase is up still opens', () async {
      addTearDown(PlatformCaps.debugOverride(const PlatformCaps(AppOs.ios)));
      addTearDown(
        () => messenger.setMockMethodCallHandler(alertActionsChannel, null),
      );
      final asked = <Object?>[];
      messenger.setMockMethodCallHandler(alertActionsChannel, (call) async {
        asked.add(call.arguments);
        return {...push(ring), 'action': RingAlerts.answer};
      });
      final s = await service(null);
      final taps = StreamController<RemoteMessage>.broadcast();
      addTearDown(taps.close);
      await s.listenForTaps(taps.stream);
      expect(asked, [true], reason: 'the last ask');
      expect(opened.single, isA<AnswerRing>());
      // The next one comes through Firebase.
      taps.add(RemoteMessage(data: push(alert)));
      await pumpEventQueue();
      expect(opened.last, isA<OpenEvent>());
      expect(opened, hasLength(2));
    });

    test('Snooze, and an alert no paired hub can read, open nothing', () async {
      final snoozed = await service(
        AlertLaunch(push: push(alert), action: EventAlerts.snooze),
      );
      expect(await snoozed.opensAtLaunch(), isNull);
      final unreadable = await service(
        const AlertLaunch(push: {'v': '1', 'ciphertext': 'abc'}),
      );
      expect(await unreadable.opensAtLaunch(), isNull);
    });

    test('Android: from the payload', () async {
      final s = await service(null);
      final payload = await s.delivery.opened(push(ring));
      final android = await service(
        AlertLaunch(payload: payload, action: RingAlerts.answer),
      );
      expect(await android.opensAtLaunch(), isA<AnswerRing>());
    });

    test(
      'iOS: the same alert, kept again for the last ask, opens once',
      () async {
        // The scene names it, then the notification delegate does, after Dart's
        // first ask (`AlertActions.launched`).
        addTearDown(PlatformCaps.debugOverride(const PlatformCaps(AppOs.ios)));
        addTearDown(
          () => messenger.setMockMethodCallHandler(alertActionsChannel, null),
        );
        messenger.setMockMethodCallHandler(
          alertActionsChannel,
          (call) async => push(ring),
        );
        final s = await service(AlertLaunch(push: push(ring)));
        expect(await s.opensAtLaunch(), isA<AnswerRing>());
        await s.listenForTaps(const Stream.empty());
        expect(opened, isEmpty);
      },
    );

    test("iOS: the last ask's alert isn't opened again by Firebase", () async {
      addTearDown(PlatformCaps.debugOverride(const PlatformCaps(AppOs.ios)));
      addTearDown(
        () => messenger.setMockMethodCallHandler(alertActionsChannel, null),
      );
      messenger.setMockMethodCallHandler(
        alertActionsChannel,
        (call) async => push(ring),
      );
      final s = await service(null);
      await s.listenForTaps(const Stream.empty());
      expect(opened.single, isA<AnswerRing>());
      // `getInitialMessage`, right after.
      await s.tapped(RemoteMessage(data: push(ring)));
      expect(opened, hasLength(1));
      await s.tapped(RemoteMessage(data: push(alert)));
      expect(opened.last, isA<OpenEvent>());
    });

    group('Android: the activity made again for a tap', () {
      // Android makes it with its first intent, then hands it the alert's: the
      // plugin keeps that one as the launch's and reports the tap as well,
      // before Dart listens (the engine keeps the message).
      Map<String, Object?> response(String payload, String? action) => {
        'notificationId': 1,
        'actionId': action,
        'payload': payload,
        'notificationResponseType': action == null ? 0 : 1,
      };

      void report(String payload, {String? action}) => channelBuffers.push(
        localNotifications.name,
        const StandardMethodCodec().encodeMethodCall(
          MethodCall(
            'didReceiveNotificationResponse',
            response(payload, action),
          ),
        ),
        (_) {},
      );

      /// What the plugin says started the app (the activity's intent).
      void launchedBy(Map<String, Object?>? tap) {
        addTearDown(
          () => messenger.setMockMethodCallHandler(localNotifications, null),
        );
        messenger.setMockMethodCallHandler(
          localNotifications,
          (call) async => switch (call.method) {
            'initialize' => true,
            'getNotificationAppLaunchDetails' => {
              'notificationLaunchedApp': tap != null,
              'notificationResponse': ?tap,
            },
            _ => null,
          },
        );
      }

      Future<(String, String)> payloads() async {
        final s = await service(null);
        return (
          (await s.delivery.opened(push(ring)))!,
          (await s.delivery.opened(push(alert)))!,
        );
      }

      setUp(() {
        addTearDown(
          PlatformCaps.debugOverride(const PlatformCaps(AppOs.android)),
        );
        AndroidFlutterLocalNotificationsPlugin.registerWith();
        // Nobody listens yet: the plugin is one for the whole process, and
        // the test before left its handler.
        channelBuffers.clearListener(localNotifications.name);
      });

      for (final (name, isRing, action) in [
        ("a ring's alert", true, null),
        ("a ring's Answer", true, RingAlerts.answer),
        ("an event's alert", false, null),
      ]) {
        test('$name that started the app opens once', () async {
          final (ringPayload, eventPayload) = await payloads();
          final (first, other) = isRing
              ? (ringPayload, eventPayload)
              : (eventPayload, ringPayload);
          Matcher opens({required bool ring}) =>
              ring ? isA<AnswerRing>() : isA<OpenEvent>();
          launchedBy(response(first, action));
          report(first, action: action);
          final s = await service(AlertLaunch(payload: first, action: action));
          await s.sessions.load();
          s.start();
          expect(await s.opensAtLaunch(), opens(ring: isRing));
          await pumpEventQueue();
          expect(opened, isEmpty, reason: 'opened at launch already');

          report(other);
          await pumpEventQueue();
          expect(opened.single, opens(ring: !isRing), reason: 'another alert');

          report(first, action: action);
          await pumpEventQueue();
          expect(opened.last, opens(ring: isRing), reason: 'again, later');
          expect(opened, hasLength(2));
        });
      }

      test('another alert tapped before Dart listens opens too', () async {
        final (ringPayload, alertPayload) = await payloads();
        launchedBy(response(alertPayload, null));
        report(alertPayload);
        final s = await service(AlertLaunch(payload: ringPayload));
        await s.sessions.load();
        s.start();
        await pumpEventQueue();
        expect(opened.single, isA<OpenEvent>());
      });

      test('a tap while the app runs opens once, however often push setup '
          'starts again', () async {
        final (ringPayload, _) = await payloads();
        launchedBy(null);
        final s = await service(null);
        await s.sessions.load();
        s.start();
        await pumpEventQueue();
        // The tap: the plugin keeps its intent as the activity's.
        launchedBy(response(ringPayload, null));
        report(ringPayload);
        s.didChangeAppLifecycleState(AppLifecycleState.resumed);
        await pumpEventQueue();
        expect(opened.single, isA<AnswerRing>());
        s.didChangeAppLifecycleState(AppLifecycleState.resumed);
        await pumpEventQueue();
        expect(opened, hasLength(1));
      });
    });
  });

  group('the launch screen', () {
    late RendererBinding binding;
    setUp(() {
      binding = RendererBinding.instance..resetFirstFrameSent();
      addTearDown(() => expect(pagesOpenAtOnce, isFalse));
    });

    testWidgets('stays until the page is on top', (tester) async {
      final open = Completer<bool>();
      var onTop = false;
      openFromLaunch(hold: true, open: () => open.future, onTop: () => onTop);
      expect(pagesOpenAtOnce, isTrue);
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(milliseconds: 200));
      expect(binding.sendFramesToEngine, isFalse);
      open.complete(true);
      await tester.pump();
      expect(binding.sendFramesToEngine, isFalse, reason: 'not there yet');
      onTop = true;
      await tester.pump();
      await tester.pump();
      expect(binding.sendFramesToEngine, isTrue);
    });

    testWidgets('goes at once when nothing opens', (tester) async {
      openFromLaunch(hold: true, open: () async => false, onTop: () => false);
      await tester.pumpWidget(const SizedBox());
      await tester.pump();
      expect(binding.sendFramesToEngine, isTrue);
    });

    testWidgets('goes after the limit, and only once', (tester) async {
      final open = Completer<bool>();
      openFromLaunch(hold: true, open: () => open.future, onTop: () => false);
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(milliseconds: 1400));
      expect(binding.sendFramesToEngine, isFalse);
      await tester.pump(const Duration(milliseconds: 100));
      expect(binding.sendFramesToEngine, isTrue);
      expect(pagesOpenAtOnce, isFalse);
      open.complete(true);
      await tester.pump();
      expect(tester.takeException(), isNull);
    });

    testWidgets("isn't held for a locked app", (tester) async {
      final open = Completer<bool>();
      openFromLaunch(hold: false, open: () => open.future, onTop: () => false);
      expect(binding.sendFramesToEngine, isTrue);
      expect(pagesOpenAtOnce, isFalse);
      await tester.pumpWidget(const SizedBox());
      open.complete(true);
      await tester.pump();
    });
  });
}
