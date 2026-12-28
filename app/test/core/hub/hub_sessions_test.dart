import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/hub/event_thumbs.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';

PairedHub hub(String id, String name) => PairedHub(
  id: id,
  name: name,
  addresses: const [HubAddress('192.168.1.76'), HubAddress('fe80::1')],
  fingerprint: 'AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE',
  publicKey: 'Zm9vYmFyYmF6cXV4Zm9vYmFyYmF6cXV4Zm9vYmFyYmE',
  deviceId: 'device-$id',
  role: HubRole.owner,
  pairedAt: testNow,
);

/// A secret store that fails to read one key, as a locked phone's does.
class _Unreadable extends MemorySecretStore {
  _Unreadable(this.key, Map<String, String> kept) {
    values.addAll(kept);
  }

  final String key;

  @override
  Future<String?> read(String key) =>
      key == this.key ? Future.error(StateError('locked')) : super.read(key);
}

void main() {
  late AppDatabase db;
  late MemorySecretStore secrets;
  late LocalPrefs prefs;

  HubSessions sessions({EventThumbs? thumbs}) => HubSessions(
    thumbs: thumbs,
    store: HubStore(dao: db.hubsDao, secrets: secrets),
    prefs: prefs,
    open: (
      hub,
      token, {
      required onAddressChanged,
      required onUnauthorized,
      required onReachChanged,
    }) => fakeHub(),
    openDemo: fakeHub,
  );

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    db = AppDatabase.memory();
    secrets = MemorySecretStore();
  });
  tearDown(() => db.close());

  test(
    'a paired hub is stored (token in the secret store) and becomes active',
    () async {
      final s = sessions();
      await s.load();
      expect(s.hasHub, isFalse);
      await s.addPaired(hub('h1', 'Home'), 'secret-token');
      expect(s.hasHub, isTrue);
      expect(s.activeHub?.name, 'Home');
      expect(secrets.values[HubStore.tokenKey('h1')], 'secret-token');
      final rows = await db.hubsDao.all();
      expect(rows.single.addresses, contains('[fe80::1]:8443'));
      expect(rows.single.toString(), isNot(contains('secret-token')));

      // A new launch picks the same hub.
      final again = sessions();
      await again.load();
      expect(again.activeHub, s.activeHub);
    },
  );

  test(
    'switching hubs rebuilds screens (generation) and is remembered',
    () async {
      final s = sessions();
      await s.addPaired(hub('h1', 'Home'), 't1');
      await s.addPaired(hub('h2', 'Cabin'), 't2');
      expect(s.activeHub?.id, 'h2');
      final gen = s.generation;
      await s.switchTo('h1');
      expect(s.activeHub?.id, 'h1');
      expect(s.generation, greaterThan(gen));
      final again = sessions();
      await again.load();
      expect(again.activeHub?.id, 'h1');
    },
  );

  test('forgetting the active hub deletes its token and moves on', () async {
    final s = sessions();
    await s.addPaired(hub('h1', 'Home'), 't1');
    await s.addPaired(hub('h2', 'Cabin'), 't2');
    await s.forget('h2');
    expect(secrets.values.containsKey(HubStore.tokenKey('h2')), isFalse);
    expect(s.activeHub?.id, 'h1');
    await s.forget('h1');
    expect(s.hasHub, isFalse);
  });

  test("forgetting a hub drops its pictures, the alerts' too, and no "
      "other hub's", () async {
    final thumbs = EventThumbs()
      ..preview('h1', 'e1', Future.value(Uint8List.fromList([1])))
      ..preview('h2', 'e1', Future.value(Uint8List.fromList([2])));
    await pumpEventQueue();
    final s = sessions(thumbs: thumbs);
    await s.addPaired(hub('h1', 'Home'), 't1');
    await s.addPaired(hub('h2', 'Cabin'), 't2');
    await s.forget('h2');
    expect(thumbs.peekPreview('h2', 'e1'), isNull);
    expect(thumbs.previewOf('h2', 'e1'), isNull);
    expect(thumbs.peekPreview('h1', 'e1'), isNotNull);
  });

  group("a home whose key isn't here (a new iPhone set up from a backup)", () {
    test("it isn't on this phone until it's rejoined", () async {
      await sessions().addPaired(hub('h1', 'Home'), 't1');
      secrets.values.remove(HubStore.tokenKey('h1'));

      final s = sessions();
      await s.load();
      expect(s.hasHub, isFalse);
      expect(s.hubs, isEmpty, reason: 'it would show as on this phone');

      await s.addPaired(hub('h1', 'Home'), 't2', replaceOther: true);
      expect(s.activeHub?.id, 'h1');
      final again = sessions();
      await again.load();
      expect(again.hubs.single.id, 'h1');
      expect(again.hasHub, isTrue);
    });

    test('another home that has its key opens', () async {
      final s = sessions();
      await s.addPaired(hub('h1', 'Home'), 't1');
      await s.addPaired(hub('h2', 'Cabin'), 't2');
      secrets.values.remove(HubStore.tokenKey('h2'));

      final again = sessions();
      await again.load();
      expect(again.activeHub?.id, 'h1');
      expect(again.hubs.map((h) => h.id), ['h1']);
    });

    test("a key that can't be read now isn't lost", () async {
      final s = sessions();
      await s.addPaired(hub('h1', 'Home'), 't1');
      await s.addPaired(hub('h2', 'Cabin'), 't2');

      secrets = _Unreadable(HubStore.tokenKey('h1'), secrets.values);
      final again = sessions();
      await again.load();
      expect(again.activeHub?.id, 'h2');
      expect(again.hubs.map((h) => h.id), ['h1', 'h2']);
    });
  });

  group('a hub claiming an id this phone has (pairing links)', () {
    PairedHub other(PairedHub h, String fingerprint) => PairedHub(
      id: h.id,
      name: 'Impostor',
      addresses: const [HubAddress('10.0.0.9')],
      fingerprint: fingerprint,
      publicKey: h.publicKey,
      deviceId: 'device-other',
      role: HubRole.owner,
      pairedAt: testNow,
    );
    const otherPin = 'ZZZZEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE';

    test('another certificate never replaces it', () async {
      final s = sessions();
      final home = hub('h1', 'Home');
      await s.addPaired(home, 't1');
      expect(s.pinnedElsewhere('h1', otherPin), isTrue);
      expect(s.pinnedElsewhere('h1', home.fingerprint), isFalse);
      expect(s.pinnedElsewhere('h2', otherPin), isFalse);
      expect(await s.addPaired(other(home, otherPin), 'evil'), isFalse);
      expect(s.hubs.single.name, 'Home');
      expect(s.hubs.single.fingerprint, home.fingerprint);
      expect(secrets.values[HubStore.tokenKey('h1')], 't1');
    });

    test('the same hub pairs again (its new token kept)', () async {
      final s = sessions();
      await s.addPaired(hub('h1', 'Home'), 't1');
      expect(await s.addPaired(hub('h1', 'Home'), 't2'), isTrue);
      expect(s.hubs, hasLength(1));
      expect(secrets.values[HubStore.tokenKey('h1')], 't2');
    });

    test('a reinstalled hub (new certificate): forget it, then pair', () async {
      final s = sessions();
      final home = hub('h1', 'Home');
      await s.addPaired(home, 't1');
      await s.forget('h1');
      expect(await s.addPaired(other(home, otherPin), 't2'), isTrue);
      expect(s.activeHub?.fingerprint, otherPin);
    });

    test(
      'a rejoin the account checked, and a restore, still replace',
      () async {
        final s = sessions();
        final home = hub('h1', 'Home');
        await s.addPaired(home, 't1');
        expect(
          await s.addPaired(other(home, otherPin), 't2', replaceOther: true),
          isTrue,
        );
        expect(s.activeHub?.fingerprint, otherPin);
        await s.replace('h1', hub('h3', 'Home'), 't3');
        expect(s.hubs.map((h) => h.id), ['h3']);
      },
    );
  });

  test('demo mode runs without a hub and is remembered', () async {
    final s = sessions();
    await s.startDemo();
    expect(s.isDemo, isTrue);
    expect(s.active?.isDemo, isTrue);
    final again = sessions();
    await again.load();
    expect(again.isDemo, isTrue);
    await again.leaveDemo();
    expect(again.hasHub, isFalse);
  });

  test('renaming updates the stored name', () async {
    final s = sessions();
    await s.addPaired(hub('h1', 'Home'), 't1');
    await s.renamed('h1', 'Casa');
    expect(s.activeHub?.name, 'Casa');
    expect((await db.hubsDao.all()).single.name, 'Casa');
  });
}
