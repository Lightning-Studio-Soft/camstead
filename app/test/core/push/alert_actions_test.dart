import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/push/alert_actions.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/core/push/push_service.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:clock/clock.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../hub/real_hub_repository_test.dart' show home;

final _clock = Clock.fixed(DateTime.utc(2026, 10, 5, 12));

class _SnoozeHub extends FakeHubRepository {
  _SnoozeHub() : super(clock: _clock);
  final asked = <(String, int)>[];
  AppFailure? unreachable;
  bool hangs = false;
  bool disposed = false;

  @override
  Future<Result<HubInfo>> hub() async => hangs
      ? await Completer<Result<HubInfo>>().future
      : unreachable == null
      ? await super.hub()
      : Err(unreachable!);

  @override
  Future<Result<NotificationSettings>> snoozeAlerts(
    String cameraId, {
    required int minutes,
  }) {
    asked.add((cameraId, minutes));
    return super.snoozeAlerts(cameraId, minutes: minutes);
  }

  @override
  Future<void> dispose() async {
    disposed = true;
    await super.dispose();
  }
}

void main() {
  final l = AppLocalizationsEn();
  late AppDatabase db;
  late MemorySecretStore secrets;
  late HubStore store;

  setUp(() async {
    secrets = MemorySecretStore();
    db = AppDatabase.memory();
    store = HubStore(dao: db.hubsDao, secrets: secrets);
    await store.save(home, 'token');
  });
  tearDown(() => db.close());

  final event = HubEvent(
    id: 'e1',
    cameraId: DemoHub.yardId,
    kind: Detection.person,
    startedAt: _clock.now(),
    hasSnapshot: false,
  );
  final payload = PushDelivery.payloadOf(
    PushEvent(hubId: home.id, event: event, cameraName: 'Backyard'),
  );

  group('the buttons', () {
    test('Android: a snooze in the background, the settings in the app', () {
      final both = EventAlerts.android(l, snooze: true);
      expect(both.map((a) => a.title), ['Snooze 1 hour', 'Alert settings']);
      expect(both.map((a) => a.showsUserInterface), [false, true]);
      expect(EventAlerts.android(l, snooze: false).single.id, 'event.settings');
      final details = eventNotificationDetails(
        channelName: 'History',
        hidePictures: true,
        actions: both,
      );
      expect(details.actions, both);
    });

    test('iOS: the same two, and the settings alone', () {
      final [both, alone] = EventAlerts.ios(l);
      expect(both.identifier, 'camstead.event');
      expect(both.actions.map((a) => a.identifier), [
        EventAlerts.snooze,
        EventAlerts.settings,
      ]);
      expect(both.actions.first.options, isEmpty, reason: 'in the background');
      expect(
        both.actions.last.options,
        contains(DarwinNotificationActionOption.foreground),
      );
      expect(alone.identifier, 'camstead.event.settings');
      expect(alone.actions.single.identifier, EventAlerts.settings);
    });

    test('no snooze where the hub is inside this phone', () async {
      expect(EventAlerts.snoozes(home), isTrue);
      expect(await snoozesOn(store, home.id), isTrue);
      expect(await snoozesOn(store, 'forgotten'), isFalse);
      final here = PairedHub(
        id: 'here',
        name: 'This phone',
        addresses: [HubAddress.tryParse('127.0.0.1:8443')!],
        fingerprint: home.fingerprint,
        publicKey: home.publicKey,
        deviceId: 'd',
        role: HubRole.owner,
        pairedAt: home.pairedAt,
      );
      expect(EventAlerts.snoozes(here), isFalse);
    });

    test('open the camera alerts, or nothing', () {
      expect(PushOpen.parse(payload), isA<OpenEvent>());
      expect(PushOpen.parse(payload, action: EventAlerts.snooze), isNull);
      for (final open in [
        PushOpen.parse(payload, action: EventAlerts.settings),
        // A tap on what a snooze said.
        PushOpen.parse(PushDelivery.alertsPayload(payload)),
      ]) {
        expect(open, isA<OpenCameraAlerts>());
        expect(open!.hubId, home.id);
        expect((open as OpenCameraAlerts).cameraId, DemoHub.yardId);
        expect(open.cameraName, 'Backyard');
      }
    });
  });

  group('the button engine on Android', () {
    // Its plugins stay registered in the process, so the UnifiedPush service
    // sends later alerts there instead of starting an engine of its own: this
    // one must listen (Android QA 2026-12-13: alerts dropped after a snooze).
    for (final id in [EventAlerts.snooze, 'event.dismiss', null]) {
      test('listens for UnifiedPush on ${id ?? 'a plain tap'}', () async {
        var listening = 0;
        await alertActionInBackground(
          NotificationResponse(
            notificationResponseType:
                NotificationResponseType.selectedNotificationAction,
            actionId: id,
          ),
          listen: () async => listening++,
        );
        expect(listening, 1);
      });
    }

    test('does nothing where there is no UnifiedPush', () async {
      addTearDown(PlatformCaps.debugOverride(const PlatformCaps(AppOs.ios)));
      await listenForUnifiedPushHere();
    });
  });

  group('Snooze 1 hour', () {
    test('tells the hub and says until when', () async {
      final hub = _SnoozeHub();
      final answer = await snoozeFromAlert(
        store,
        payload,
        openHub: (_, token) {
          expect(token, 'token');
          return hub;
        },
      );
      expect(hub.asked, [(DemoHub.yardId, 60)]);
      expect(hub.disposed, isTrue);
      expect(answer!.ok, isTrue);
      expect(answer.title, startsWith('Snoozed until '));
      expect(answer.body, 'Backyard');
      expect(answerForIos(answer), {
        'ok': true,
        'title': answer.title,
        'body': 'Backyard',
      });
    });

    test('says so when the hub is out of reach', () async {
      final hub = _SnoozeHub()
        ..unreachable = const AppFailure(FailureKind.offline);
      final answer = await snoozeFromAlert(
        store,
        payload,
        openHub: (_, _) => hub,
      );
      expect(hub.asked, isEmpty);
      expect(answer!.ok, isFalse);
      expect(answer.title, "Couldn't snooze");
      expect(answerForIos(null), answerForIos(answer));
    });

    test('an older hub without snooze is a failure, not a success', () async {
      final hub = _SnoozeHub()..legacyAlerts = const NotificationSettings();
      final answer = await snoozeFromAlert(
        store,
        payload,
        openHub: (_, _) => hub,
      );
      expect(answer!.ok, isFalse);
    });

    test('gives up in time, and asks nothing for a forgotten hub', () async {
      final hub = _SnoozeHub()..hangs = true;
      final slow = AlertSnoozer(
        store: store,
        openHub: (_, _) => hub,
        timeout: const Duration(milliseconds: 10),
      );
      final r = await slow.snooze(home.id, DemoHub.yardId);
      expect(r.failureOrNull?.kind, FailureKind.offline);
      expect(hub.disposed, isTrue);
      final gone = await AlertSnoozer(
        store: store,
        openHub: (_, _) => fail('no hub to open'),
      ).snooze('forgotten', DemoHub.yardId);
      expect(gone.failureOrNull?.kind, FailureKind.unauthorized);
    });
  });

  test('iOS Settings opens the alert’s camera, else every camera', () async {
    final vector = (jsonDecode(
      File('../contracts/fixtures/push/event.json').readAsStringSync(),
    ) as Map).cast<String, dynamic>();
    final hubId = vector['hubId'] as String;
    await secrets.write(PushCipher.seedKey, vector['deviceSeed'] as String);
    await store.save(
      PairedHub(
        id: hubId,
        name: 'Home',
        addresses: home.addresses,
        fingerprint: home.fingerprint,
        publicKey: home.publicKey,
        deviceId: 'd',
        role: HubRole.owner,
        pairedAt: home.pairedAt,
      ),
      'token',
    );
    SharedPreferences.setMockInitialValues({});
    final sessions = HubSessions(
      store: store,
      prefs: await LocalPrefs.open(),
      open: (
        hub,
        token, {
        required onAddressChanged,
        required onUnauthorized,
        required onReachChanged,
      }) => FakeHubRepository(clock: _clock),
      openDemo: () => FakeHubRepository(clock: _clock),
    );
    await sessions.load();
    final opened = <PushOpen>[];
    final service = PushService(
      sessions: sessions,
      store: store,
      cipher: PushCipher(secrets, clock: _clock),
      openHub: (_, _) => _SnoozeHub(),
      onTap: opened.add,
    );
    await service.openAlertSettings({
      'v': '1',
      'ciphertext': vector['ciphertext'],
    });
    await service.openAlertSettings({});
    expect(opened.first, isA<OpenCameraAlerts>());
    expect(opened.first.hubId, hubId);
    expect(opened.last, isA<OpenAlerts>());
    await service.dispose();
    sessions.dispose();
  });
}
