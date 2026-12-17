import 'dart:async';
import 'dart:convert';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/push/push_service.dart';
import 'package:camstead/core/push/push_share.dart';
import 'package:camstead/core/push/unified_push.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:clock/clock.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:unifiedpush/unifiedpush.dart';

import '../hub/real_hub_repository_test.dart' show home;

final pushClock = Clock.fixed(DateTime.utc(2026, 10, 5));

class RegistrationHub extends FakeHubRepository {
  RegistrationHub(this.register) : super(clock: pushClock);
  final Future<Result<void>> Function(PushRegistration) register;
  @override
  Future<Result<void>> registerPush(PushRegistration registration) =>
      register(registration);
}

/// The hub the app has open (its id, not the demo one).
class OpenHub extends RegistrationHub {
  OpenHub(super.register);
  bool disposed = false;
  @override
  String get hubId => home.id;
  @override
  Future<void> dispose() async {
    disposed = true;
    await super.dispose();
  }
}

void main() {
  late AppDatabase db;
  late HubStore store;
  late HubSessions sessions;
  late PushService service;
  late List<(String, PushRegistration)> sent;
  Future<Result<void>> Function(PushRegistration)? handler;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    final secrets = MemorySecretStore();
    db = AppDatabase.memory();
    store = HubStore(dao: db.hubsDao, secrets: secrets);
    await store.save(home, 'local-device-token');
    sessions = HubSessions(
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
    sent = [];
    handler = null;
    service = PushService(
      sessions: sessions,
      store: store,
      cipher: PushCipher(secrets, clock: pushClock),
      retryDelay: const Duration(milliseconds: 10),
      onTap: (_) {},
      openHub: (hub, token) => RegistrationHub((registration) async {
        expect(token, 'local-device-token');
        sent.add((hub.deviceId, registration));
        return await (handler?.call(registration) ??
            Future.value(const Ok(null)));
      }),
    );
  });
  tearDown(() async {
    await service.dispose();
    sessions.dispose();
    await db.close();
  });

  test(
    'registration is idempotent; token rotation reuses the device key',
    () async {
      await service.updateToken('first');
      await service.updateToken('first');
      expect(sent, hasLength(1));
      await service.updateToken('second');
      expect(sent, hasLength(2));
      expect(sent.last.$2.token, 'second');
      expect(sent.last.$2.publicKey, sent.first.$2.publicKey);
      expect(sent.last.$2.provider, 'fcm');
    },
  );

  test('re-pairing the same hub registers its new device identity', () async {
    await service.updateToken('same');
    final replacement = PairedHub(
      id: home.id,
      name: home.name,
      addresses: home.addresses,
      fingerprint: home.fingerprint,
      publicKey: home.publicKey,
      deviceId: 'new-device',
      role: home.role,
      pairedAt: home.pairedAt,
    );
    await store.save(replacement, 'local-device-token');
    await service.updateToken('same');
    expect(sent.map((s) => s.$1), [home.deviceId, 'new-device']);
  });

  test(
    'offline registration retries, then forgetting stops future sends',
    () async {
      final retried = Completer<void>();
      handler = (_) async {
        if (sent.length == 1) return const Err(AppFailure(FailureKind.offline));
        retried.complete();
        return const Ok(null);
      };
      await service.updateToken('token');
      await retried.future.timeout(const Duration(seconds: 2));
      await Future<void>.delayed(const Duration(milliseconds: 20));
      expect(sent, hasLength(2));
      await store.remove(home.id);
      await service.updateToken('rotated');
      expect(sent, hasLength(2));
    },
  );

  test('disposed services ignore late token callbacks', () async {
    await service.dispose();
    await service.updateToken('late');
    expect(sent, isEmpty);
  });

  test('a UnifiedPush endpoint registers with its Web Push keys', () async {
    const keys = WebPushKeys(
      p256dh: 'BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4',
      auth: 'BTBZMqHH6r4Tts7J_aSIgg',
    );
    await service.updateAddress(
      const PushAddress.unifiedPush('https://ntfy.example.net/upA?up=1', keys),
    );
    await service.updateAddress(
      const PushAddress.unifiedPush('https://ntfy.example.net/upA?up=1', keys),
    );
    expect(sent, hasLength(1));
    final reg = sent.single.$2;
    expect(reg.provider, 'unifiedpush');
    expect(reg.token, 'https://ntfy.example.net/upA?up=1');
    expect(reg.webPush, keys);
    expect(reg.publicKey, isNotNull);
    expect(reg.toString(), isNot(contains('ntfy')));
    // A new endpoint (the distributor moved) registers again.
    await service.updateAddress(
      const PushAddress.unifiedPush('https://ntfy.example.net/upB?up=1', keys),
    );
    expect(sent, hasLength(2));
  });

  // iOS (d13436c): no Firebase or APNs token until the person allows alerts.
  // [allowed] is the system's answer; [answer] is what the prompt gives.
  ({PushService ios, int Function() tokens}) iosPush({
    required bool Function() allowed,
    Future<void> Function()? answer,
  }) {
    var tokens = 0;
    final ios = PushService(
      sessions: sessions,
      store: store,
      cipher: PushCipher(MemorySecretStore(), clock: pushClock),
      fcm: true,
      retryDelay: const Duration(milliseconds: 10),
      startFcm: () async => allowed(),
      fcmToken: () async {
        tokens++;
        return 'made';
      },
      askFcm: answer ?? () async {},
      onTap: (_) {},
      openHub: (hub, token) => RegistrationHub((registration) async {
        sent.add((hub.deviceId, registration));
        return const Ok(null);
      }),
    );
    return (ios: ios, tokens: () => tokens);
  }

  Future<void> settle() =>
      Future<void>.delayed(const Duration(milliseconds: 200));

  testWidgets('no push token is made before alerts are allowed', (
    tester,
  ) async {
    addTearDown(PlatformCaps.debugOverride(const PlatformCaps(AppOs.ios)));
    await tester.runAsync(() async {
      var allowed = false;
      final (:ios, :tokens) = iosPush(allowed: () => allowed);
      await sessions.load();
      ios.start();
      await settle();
      expect(tokens(), 0);
      expect(sent, isEmpty);

      // Allowed in the system's settings, then back to the app.
      allowed = true;
      ios.didChangeAppLifecycleState(AppLifecycleState.resumed);
      await settle();
      expect(tokens(), 1);
      expect(sent.single.$2.token, 'made');
      await ios.dispose();
    });
  });

  testWidgets("a fresh install that allows from the app's sheet registers", (
    tester,
  ) async {
    addTearDown(PlatformCaps.debugOverride(const PlatformCaps(AppOs.ios)));
    await tester.runAsync(() async {
      var allowed = false;
      final (:ios, :tokens) = iosPush(
        allowed: () => allowed,
        answer: () async => allowed = true,
      );
      await sessions.load();
      ios.start();
      await settle();
      expect(tokens(), 0);

      await ios.askPermission();
      await settle();
      expect(tokens(), 1);
      expect(sent.single.$2.token, 'made');
      await ios.dispose();
    });
  });

  testWidgets('allowing while setup is still reading the answer registers', (
    tester,
  ) async {
    addTearDown(PlatformCaps.debugOverride(const PlatformCaps(AppOs.ios)));
    await tester.runAsync(() async {
      // The prompt's dismissal resumes the app, whose setup reads the old
      // answer while the sheet's own request comes back.
      var allowed = false;
      final (:ios, :tokens) = iosPush(
        allowed: () => allowed,
        answer: () async {
          allowed = true;
        },
      );
      await sessions.load();
      ios
        ..start()
        ..didChangeAppLifecycleState(AppLifecycleState.resumed);
      await ios.askPermission();
      await settle();
      expect(tokens(), 1);
      expect(sent.single.$2.token, 'made');
      await ios.dispose();
    });
  });

  testWidgets('an update that already allowed alerts registers at start', (
    tester,
  ) async {
    addTearDown(PlatformCaps.debugOverride(const PlatformCaps(AppOs.ios)));
    await tester.runAsync(() async {
      final (:ios, :tokens) = iosPush(allowed: () => true);
      await sessions.load();
      ios.start();
      await settle();
      expect(tokens(), 1);
      expect(sent.single.$2.token, 'made');
      await ios.dispose();
    });
  });

  testWidgets('refused, then allowed in the system settings, registers', (
    tester,
  ) async {
    addTearDown(PlatformCaps.debugOverride(const PlatformCaps(AppOs.ios)));
    await tester.runAsync(() async {
      var allowed = false;
      final (:ios, :tokens) = iosPush(allowed: () => allowed);
      await sessions.load();
      ios.start();
      await ios.askPermission(); // "Don't Allow"
      await settle();
      expect(tokens(), 0);
      expect(sent, isEmpty);

      allowed = true;
      ios.didChangeAppLifecycleState(AppLifecycleState.resumed);
      await settle();
      expect(tokens(), 1);
      expect(sent.single.$2.token, 'made');
      await ios.dispose();
    });
  });

  test(
    'the open hub registers on its own connection, never a second one',
    () async {
      final throughOpen = <PushRegistration>[];
      final open = OpenHub((r) async {
        throughOpen.add(r);
        return const Ok(null);
      });
      final active = HubSessions(
        store: store,
        prefs: await LocalPrefs.open(),
        open: (
          hub,
          token, {
          required onAddressChanged,
          required onUnauthorized,
          required onReachChanged,
        }) => open,
        openDemo: () => FakeHubRepository(clock: pushClock),
      );
      await active.load();
      var opened = 0;
      final launch = PushService(
        sessions: active,
        store: store,
        cipher: PushCipher(MemorySecretStore(), clock: pushClock),
        onTap: (_) {},
        openHub: (hub, token) {
          opened++;
          return RegistrationHub((_) async => const Ok(null));
        },
      );
      await launch.updateToken('at-launch');
      expect(opened, 0);
      expect(throughOpen.single.token, 'at-launch');
      expect(open.disposed, isFalse);
      await launch.dispose();
      active.dispose();
    },
  );
  test("iOS: the extension's share follows the paired hubs", () async {
    final secrets = MemorySecretStore();
    final shared = MemorySecretStore();
    final cipher = PushCipher(secrets, clock: pushClock);
    final ios = PushService(
      sessions: sessions,
      store: store,
      cipher: cipher,
      share: PushShare(shared),
      onTap: (_) {},
      openHub: (hub, token) => RegistrationHub((_) async => const Ok(null)),
    );
    addTearDown(ios.dispose);
    await ios.updateShare();
    final json = (jsonDecode(shared.values[PushShare.key]!) as Map)
        .cast<String, dynamic>();
    expect(json['hubIds'], [home.id]);
    expect(json['seed'], await cipher.seed());
    expect((json['labels'] as Map)['person'], 'Person');

    await store.remove(home.id);
    await ios.updateShare();
    expect(shared.values, isEmpty);
  });

  test('only messages the hub encrypted to this phone count', () {
    final data = UnifiedPushChannel.dataOf(
      PushMessage(
        Uint8List.fromList(utf8.encode('{"v":"1","ciphertext":"abc"}')),
        true,
      ),
    );
    expect(data, {'v': '1', 'ciphertext': 'abc'});
    expect(
      UnifiedPushChannel.dataOf(
        PushMessage(Uint8List.fromList(utf8.encode('{"v":"1"}')), false),
      ),
      isNull,
    );
    expect(
      UnifiedPushChannel.dataOf(PushMessage(Uint8List.fromList([1, 2]), true)),
      isNull,
    );
  });
}
