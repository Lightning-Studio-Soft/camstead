import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_read_cache.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:clock/clock.dart';
import 'package:dio/dio.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import 'real_hub_repository_test.dart' show FakeAdapter, Handler, fixture, home;

/// A clock tests move by hand.
class ManualClock {
  DateTime now = DateTime.utc(2026, 12, 9, 12);
  Clock get clock => Clock(() => now);
}

Json hubJson({String name = 'Home'}) => {
  ...asJson(fixture('hub.json')),
  'name': name,
};

RealHubRepository cachedRepo(
  Handler handler,
  HubReadCache cache, {
  Clock? clock,
}) => RealHubRepository(
  hub: home,
  token: 'tok',
  clock: clock,
  cache: cache,
  clientFactory: (a, {token}) => HubClient(
    address: a,
    pin: home.fingerprint,
    dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
      ..httpClientAdapter = FakeAdapter(a, handler),
  ),
  connector: (_) => Completer<Never>().future,
);

DioException down(RequestOptions o) =>
    DioException.connectionError(requestOptions: o, reason: 'no route');

void main() {
  group('HubReadCache', () {
    test('keys sort the query and leave out empty values', () {
      expect(
        HubReadCache.keyOf('/v1/events', {'limit': 50, 'cameraId': 'c1'}),
        '/v1/events?cameraId=c1&limit=50',
      );
      expect(
        HubReadCache.keyOf('/v1/events', {'before': null, 'limit': 50}),
        '/v1/events?limit=50',
      );
      expect(HubReadCache.rootOf('/v1/cameras/abc/ptz'), 'cameras');
    });

    test('keeps the least recently used within its bounds', () {
      final c = HubReadCache(hubId: 'h', maxEntries: 2, maxEntryBytes: 64);
      expect(c.put('/v1/a', {'n': 1}), isTrue);
      expect(c.put('/v1/b', {'n': 2}), isTrue);
      c.get('/v1/a');
      expect(c.put('/v1/c', {'n': 3}), isTrue);
      expect(c.peek('/v1/b'), isNull, reason: 'least recently used');
      expect(c.peek('/v1/a'), isNotNull);
      expect(c.put('/v1/big', {'s': 'x' * 100}), isFalse, reason: 'too big');
      expect(c.length, 2);
    });

    test('never keeps a secret', () {
      final c = HubReadCache(hubId: 'h');
      for (final (path, body) in [
        ('/v1/hub/history', {'key': 'u8kxI0Jx', 'enabled': true}),
        (
          '/v1/devices',
          {
            'devices': [
              {'id': 'd', 'token': 'abc'},
            ],
          },
        ),
        ('/v1/cameras/c1', {'password': 'hunter2'}),
        ('/v1/pairing-codes', {'expiresAt': 'x'}),
        ('/v1/invites', {'id': 'i'}),
        ('/v1/hub/backup', {'seed': 'x'}),
        ('/v1/ice', {'credential': 'turn'}),
      ]) {
        expect(c.put(path, body), isFalse, reason: path);
      }
      expect(c.length, 0);
      // A flag named like a secret is no secret.
      expect(c.put('/v1/catalog', {'token': true, 'apiKey': false}), isTrue);
    });

    test('a write drops its resource and what it changes', () {
      final c = HubReadCache(hubId: 'h')
        ..put('/v1/cameras', {'cameras': <Object>[]})
        ..put('/v1/cameras/c1', {'id': 'c1'})
        ..put('/v1/devices', {'devices': <Object>[]})
        ..put('/v1/mode', {'mode': 'home'})
        ..put('/v1/events?limit=50', {'events': <Object>[]});
      final before = c.writes;
      c.wrote('/v1/groups/g1');
      expect(c.writes, before + 1);
      expect(c.peek('/v1/cameras'), isNull);
      expect(c.peek('/v1/cameras/c1'), isNull);
      expect(c.peek('/v1/devices'), isNull);
      expect(c.peek('/v1/mode'), isNotNull);
      c.wrote('/v1/cameras/c1/privacy');
      expect(c.peek('/v1/events?limit=50'), isNull);
      expect(c.peek('/v1/mode'), isNotNull);
    });

    test('is saved per hub, read back, and cleared with its file', () async {
      final dir = await Directory.systemTemp.createTemp('hub-cache');
      addTearDown(() => dir.delete(recursive: true));
      final store = HubCacheStore(dir: dir);
      final c = store.forHub(home.id);
      await c.ready;
      c
        ..put('/v1/hub', hubJson())
        ..lastRoute = LastRoute.remote;
      await c.flush();
      final file = File('${dir.path}/${home.id}.json');
      expect(file.existsSync(), isTrue);
      expect(file.readAsStringSync(), isNot(contains('tok')));

      final again = HubReadCache(hubId: home.id, file: file);
      await again.ready;
      expect(again.peek('/v1/hub')?.body['name'], 'Home');
      expect(again.lastRoute, LastRoute.remote);
      // Another hub's file is never read as this one's.
      final other = HubReadCache(hubId: 'other', file: file);
      await other.ready;
      expect(other.length, 0);

      await store.clear(home.id);
      expect(file.existsSync(), isFalse);
      final fresh = store.forHub(home.id);
      await fresh.ready;
      expect(fresh.length, 0);
      expect(fresh.lastRoute, isNull);
    });
  });

  group('reads through the cache', () {
    test('a kept read shows at once and refreshes in the background; a '
        'different answer says so', () async {
      final clock = ManualClock();
      final cache = HubReadCache(hubId: home.id, clock: clock.clock)
        ..put(
          '/v1/hub',
          hubJson(name: 'Old'),
          at: clock.now.subtract(const Duration(minutes: 5)),
        );
      final gate = Completer<void>();
      var asked = 0;
      final r = cachedRepo(
        (a, o) async {
          asked++;
          await gate.future;
          return (200, hubJson(name: 'New'));
        },
        cache,
        clock: clock.clock,
      );
      final refreshed = r.updates.firstWhere((u) => u is ReadsRefreshed);

      final first = await r.hub();
      expect(first.valueOrNull?.name, 'Old', reason: 'without waiting');
      await pumpEventQueue();
      expect(asked, 1, reason: 'asked again in the background');

      gate.complete();
      await refreshed;
      expect(cache.peek('/v1/hub')?.body['name'], 'New');
      expect((await r.hub()).valueOrNull?.name, 'New');
      expect(asked, 1, reason: 'just refreshed: not asked again');
      await r.dispose();
    });

    test('the same answer again says nothing', () async {
      final clock = ManualClock();
      final cache = HubReadCache(hubId: home.id, clock: clock.clock)
        ..put(
          '/v1/mode',
          asJson(fixture('mode.json')),
          at: clock.now.subtract(const Duration(minutes: 1)),
        );
      final r = cachedRepo(
        (a, o) async => (200, fixture('mode.json')),
        cache,
        clock: clock.clock,
      );
      final updates = <HubUpdate>[];
      r.updates.listen(updates.add);
      expect((await r.mode()).isOk, isTrue);
      await pumpEventQueue();
      expect(updates.whereType<ReadsRefreshed>(), isEmpty);
      await r.dispose();
    });

    test(
      'a write drops what it changes: never the old value after a save',
      () async {
        final clock = ManualClock();
        final cache = HubReadCache(hubId: home.id, clock: clock.clock);
        var name = 'Home';
        final paths = <String>[];
        final r = cachedRepo(
          (a, o) async {
            paths.add('${o.method} ${o.path}');
            if (o.method == 'PATCH') {
              name = (o.data as Map)['name'] as String;
            }
            return (200, hubJson(name: name));
          },
          cache,
          clock: clock.clock,
        );
        expect((await r.hub()).valueOrNull?.name, 'Home');
        expect(cache.peek('/v1/hub'), isNotNull);
        expect((await r.renameHub('Cabin')).isOk, isTrue);
        expect(cache.peek('/v1/hub'), isNull);
        expect((await r.hub()).valueOrNull?.name, 'Cabin');
        expect(paths, ['GET /v1/hub', 'PATCH /v1/hub', 'GET /v1/hub']);
        await r.dispose();
      },
    );

    test("a camera's alert settings come back whole from what was kept, "
        'and a save drops it', () async {
      final clock = ManualClock();
      final cache = HubReadCache(hubId: home.id, clock: clock.clock);
      var body = asJson(fixture('notification_settings_cameras.json'));
      final paths = <String>[];
      final r = cachedRepo(
        (a, o) async {
          paths.add('${o.method} ${o.path}');
          if (o.method == 'PUT') body = asJson(o.data);
          return (200, body);
        },
        cache,
        clock: clock.clock,
      );
      const path = '/v1/devices/current/notifications';
      final first = (await r.notificationSettings()).valueOrNull!;
      expect(first.homeCameras, hasLength(2));
      expect(cache.peek(path), isNotNull);
      // Read back from what this phone kept: the new fields too.
      final kept = (await r.notificationSettings()).valueOrNull!;
      expect(kept, first);
      expect(kept.cameraMutedKinds.values.single, [
        Detection.pet,
        Detection.visitor,
      ]);
      expect(paths, ['GET $path'], reason: 'served from the cache');

      final next = kept.copyWith(homeCameras: const []);
      expect((await r.setNotificationSettings(next)).isOk, isTrue);
      expect(cache.peek(path), isNull, reason: 'the save drops it');
      final after = (await r.notificationSettings()).valueOrNull!;
      expect(after.homeCameras, isEmpty);
      expect(after.cameraMutedKinds, kept.cameraMutedKinds);
      expect(paths, ['GET $path', 'PUT $path', 'GET $path']);
      await r.dispose();
    });

    test('an answer asked for before a write is not kept', () async {
      final clock = ManualClock();
      final cache = HubReadCache(hubId: home.id, clock: clock.clock);
      final slow = Completer<void>();
      final r = cachedRepo(
        (a, o) async {
          if (o.method == 'GET') {
            await slow.future;
            return (200, asJson(fixture('mode.json')));
          }
          return (200, {...asJson(fixture('mode.json')), 'mode': 'home'});
        },
        cache,
        clock: clock.clock,
      );
      final read = r.mode();
      await pumpEventQueue();
      expect((await r.setMode(HubMode.home)).isOk, isTrue);
      slow.complete();
      expect((await read).isOk, isTrue);
      expect(cache.peek('/v1/mode'), isNull);
      await r.dispose();
    });

    test('offline: the kept read, with how old it is', () async {
      final clock = ManualClock();
      final at = clock.now.subtract(const Duration(minutes: 5));
      final cache = HubReadCache(hubId: home.id, clock: clock.clock)
        ..put('/v1/cameras', asJson(fixture('camera_list.json')), at: at);
      final r = cachedRepo(
        (a, o) async => throw down(o),
        cache,
        clock: clock.clock,
      );
      final stale = r.updates.firstWhere((u) => u is StaleChanged);
      final cams = await r.cameras();
      expect(cams.valueOrNull?.single.name, 'Living Room');
      expect(await stale, StaleChanged(at));
      expect(r.staleSince, at);
      await r.dispose();
    });

    test('the hub answering again clears the offline age', () async {
      final clock = ManualClock();
      final at = clock.now.subtract(const Duration(minutes: 5));
      final cache = HubReadCache(hubId: home.id, clock: clock.clock)
        ..put('/v1/mode', asJson(fixture('mode.json')), at: at);
      var up = false;
      final r = cachedRepo(
        (a, o) async {
          if (!up) throw down(o);
          return (200, fixture('mode.json'));
        },
        cache,
        clock: clock.clock,
      );
      await r.mode();
      await pumpEventQueue();
      expect(r.staleSince, at);
      up = true;
      clock.now = clock.now.add(const Duration(minutes: 1));
      await r.mode();
      await pumpEventQueue();
      expect(r.staleSince, isNull);
      await r.dispose();
    });

    test('nothing kept and no answer: offline within 5 s; the late answer '
        'still lands and the screen loads again', () {
      fakeAsync((async) {
        final cache = HubReadCache(hubId: home.id);
        final gate = Completer<void>();
        final r = cachedRepo((a, o) async {
          await gate.future;
          return (200, fixture('device_list.json'));
        }, cache);
        Result<Object>? got;
        var refreshed = false;
        r.updates.listen((u) => refreshed |= u is ReadsRefreshed);
        unawaited(r.devices().then((v) => got = v));
        async.elapse(const Duration(seconds: 4));
        expect(got, isNull);
        async.elapse(const Duration(seconds: 2));
        expect(got?.failureOrNull?.kind, FailureKind.offline);
        gate.complete();
        async.elapse(const Duration(seconds: 1));
        expect(cache.peek('/v1/devices'), isNotNull);
        expect(refreshed, isTrue);
        unawaited(r.dispose());
        async.flushMicrotasks();
      });
    });

    test('a read that comes back gone is not shown again', () async {
      final clock = ManualClock();
      final cache = HubReadCache(hubId: home.id, clock: clock.clock)
        ..put(
          '/v1/cameras/c1',
          asJson(asJsonList(asJson(fixture('camera_list.json'))['cameras'])[0]),
          at: clock.now.subtract(const Duration(minutes: 1)),
        );
      final r = cachedRepo(
        (a, o) async => (
          404,
          {
            'error': {'code': 'not_found', 'message': 'gone'},
          },
        ),
        cache,
        clock: clock.clock,
      );
      final refreshed = r.updates.firstWhere((u) => u is ReadsRefreshed);
      expect((await r.camera('c1')).isOk, isTrue);
      await refreshed;
      expect(cache.peek('/v1/cameras/c1'), isNull);
      expect((await r.camera('c1')).failureOrNull?.kind, FailureKind.notFound);
      await r.dispose();
    });

    test('the hub inside this app keeps nothing', () async {
      final cache = HubReadCache(hubId: home.id);
      final r = RealHubRepository(
        hub: home,
        token: 'tok',
        onDevice: true,
        cache: cache,
        clientFactory: (a, {token}) => HubClient(
          address: a,
          pin: home.fingerprint,
          dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
            ..httpClientAdapter = FakeAdapter(
              a,
              (a, o) async => (200, fixture('hub.json')),
            ),
        ),
        connector: (_) => Completer<Never>().future,
      );
      expect((await r.hub()).isOk, isTrue);
      expect(cache.length, 0);
      await r.dispose();
    });
  });

  group('forgetting', () {
    late AppDatabase db;
    late LocalPrefs prefs;

    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      prefs = await LocalPrefs.open();
      db = AppDatabase.memory();
    });
    tearDown(() => db.close());

    test(
      'forgetting the hub or being removed by it clears what was kept',
      () async {
        final dir = await Directory.systemTemp.createTemp('hub-cache');
        addTearDown(() => dir.delete(recursive: true));
        final store = HubCacheStore(dir: dir);
        final sessions = HubSessions(
          store: HubStore(dao: db.hubsDao, secrets: MemorySecretStore()),
          prefs: prefs,
          cache: store,
          open: (
            hub,
            token, {
            required onAddressChanged,
            required onUnauthorized,
            required onReachChanged,
          }) => fakeHub(),
          openDemo: fakeHub,
        );
        await sessions.addPaired(home, 'tok');
        final c = store.forHub(home.id);
        await c.ready;
        c.put('/v1/hub', hubJson());
        await c.flush();
        final file = File('${dir.path}/${home.id}.json');
        expect(file.existsSync(), isTrue);

        await sessions.forget(home.id);
        expect(file.existsSync(), isFalse);
        final after = store.forHub(home.id);
        await after.ready;
        expect(after.peek('/v1/hub'), isNull);
        // The old copy keeps nothing more either.
        expect(c.put('/v1/hub', hubJson()), isFalse);
      },
    );

    test('a new role on the hub drops what was kept', () async {
      final store = HubCacheStore();
      void Function(PairedHub)? reach;
      final sessions = HubSessions(
        store: HubStore(dao: db.hubsDao, secrets: MemorySecretStore()),
        prefs: prefs,
        cache: store,
        open:
            (
              hub,
              token, {
              required onAddressChanged,
              required onUnauthorized,
              required onReachChanged,
            }) {
              reach = onReachChanged;
              return fakeHub();
            },
        openDemo: fakeHub,
      );
      await sessions.addPaired(home, 'tok');
      final c = store.forHub(home.id)
        ..put('/v1/devices', {'devices': <Object>[]});
      expect(c.length, 1);
      reach!(home.withRole(HubRole.viewer));
      await pumpEventQueue();
      expect(store.forHub(home.id).length, 0);
    });
  });

  group('which way first', () {
    test('the cache remembers the way that worked', () async {
      final cache = HubReadCache(hubId: home.id);
      final r = cachedRepo((a, o) async => (200, fixture('mode.json')), cache);
      expect((await r.mode()).isOk, isTrue);
      expect(cache.lastRoute, LastRoute.lan);
      await r.dispose();
    });

    test('saved and read back as JSON', () async {
      final dir = await Directory.systemTemp.createTemp('hub-cache');
      addTearDown(() => dir.delete(recursive: true));
      final file = File('${dir.path}/h.json');
      final c = HubReadCache(hubId: 'h', file: file)..lastRoute = LastRoute.lan;
      await c.flush();
      expect((jsonDecode(file.readAsStringSync()) as Map)['route'], 'lan');
    });
  });
}
