import 'dart:async';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/api/hub_socket.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_probe.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/remote/ice_store.dart';
import 'package:camstead/core/remote/remote_session.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:clock/clock.dart';
import 'package:dio/dio.dart';
import 'package:drift/native.dart';
import 'package:flutter_test/flutter_test.dart';

import '../api/hub_socket_test.dart' show FakeConnection;
import 'real_hub_repository_test.dart' show FakeAdapter, Handler, fixture, home;

/// Phase 2b on the phone: the hub's VPN addresses and helper, learned from
/// it; the home network before the VPN before the helper; TURN credentials
/// kept for when they're needed.
const fp = 'AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE';
const code = 'BbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE';
const lan = HubAddress('192.168.1.76');
const vpn = HubAddress('100.101.102.103');
const magic = HubAddress('hub.tail1234.ts.net');

final away = PairedHub(
  id: home.id,
  name: home.name,
  addresses: const [lan],
  vpnAddresses: const [vpn],
  fingerprint: home.fingerprint,
  publicKey: home.publicKey,
  deviceId: home.deviceId,
  role: home.role,
  pairedAt: home.pairedAt,
);

class MemoryIce implements IceStore {
  final saved = <String, IceConfig>{};
  @override
  Future<IceConfig?> read(String hubId) async => saved[hubId];
  @override
  Future<void> write(String hubId, IceConfig config) async =>
      saved[hubId] = config;
}

DioException down(RequestOptions o) =>
    DioException.connectionError(requestOptions: o, reason: 'no route');

RealHubRepository repo(
  PairedHub hub,
  Handler handler, {
  SocketConnector? connector,
  RemoteSessionFactory? openRemote,
  String defaultHelperUrl = '',
  void Function(PairedHub)? learned,
  IceStore? ice,
  Clock? clock,
}) => RealHubRepository(
  hub: hub,
  token: 'tok',
  clientFactory: (a, {token}) => HubClient(
    address: a,
    pin: hub.fingerprint,
    dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
      ..httpClientAdapter = FakeAdapter(a, handler),
  ),
  connector: connector ?? (_) => Completer<SocketConnection>().future,
  openRemote: openRemote,
  defaultHelperUrl: defaultHelperUrl,
  onReachChanged: learned,
  iceStore: ice,
  clock: clock,
  tempDir: () async => Directory.systemTemp,
);

void main() {
  group('pairing links', () {
    test('x= lists the VPN apart from the home network', () {
      final link = PairLink.parse(
        'camstead://pair?v=1&h=h1&n=Home&a=192.168.1.76:8443'
        '&x=100.101.102.103:8443,hub.tail1234.ts.net:8443,%5Bfd7a::1%5D:8443,192.168.1.76:8443'
        '&fp=$fp&c=$code',
      );
      expect(link.addresses, [lan]);
      expect(link.vpnAddresses, [vpn, magic, const HubAddress('fd7a::1')]);
      expect(link.allAddresses.first, lan);
    });

    test('a VPN address alone is enough', () {
      final link = PairLink.parse(
        'camstead://pair?v=1&h=h1&a=&x=100.101.102.103:8443&fp=$fp&c=$code',
      );
      expect(link.addresses, isEmpty);
      expect(link.allAddresses, [vpn]);
      expect(
        () => PairLink.parse('camstead://pair?v=1&h=h1&a=&x=&fp=$fp&c=$code'),
        throwsA(isA<PairLinkException>()),
      );
    });
  });

  group('paired hub', () {
    test('home network first, even when the VPN answered last', () {
      expect(away.copyWith(lastAddress: vpn).orderedAddresses, [lan, vpn]);
      final two = away.withReach(
        HubInfo.fromJson(fixture('hub.json') as Map<String, dynamic>),
      );
      expect(two.copyWith(lastAddress: magic).orderedAddresses, [
        lan,
        vpn,
        magic,
      ]);
      expect(away.isVpn(vpn), isTrue);
      expect(away.isVpn(lan), isFalse);
    });

    test('takes what the hub reports and keeps what still worked', () {
      final paired = away.copyWith(lastAddress: const HubAddress('10.0.2.2'));
      final info = HubInfo.fromJson(
        fixture('hub.json') as Map<String, dynamic>,
      );
      final learned = PairedHub(
        id: paired.id,
        name: paired.name,
        addresses: const [HubAddress('10.0.2.2'), lan],
        fingerprint: paired.fingerprint,
        publicKey: paired.publicKey,
        deviceId: paired.deviceId,
        role: paired.role,
        pairedAt: paired.pairedAt,
      ).withReach(info);
      expect(learned.addresses, [lan, const HubAddress('10.0.2.2')]);
      expect(learned.vpnAddresses, [vpn, magic]);
      expect(learned.helperUrl, 'https://helper.example.net');
      expect(learned.reachDiffers(learned), isFalse);
      expect(learned.reachDiffers(away), isTrue);

      // Never more than six of each kind, newest first.
      var many = away;
      for (var i = 0; i < 10; i++) {
        many = many.withReach(
          HubInfo(
            id: away.id,
            name: 'Home',
            version: '0.1.0',
            time: DateTime.utc(2026, 10, 9),
            cameraCount: 0,
            mode: HubMode.home,
            publicKey: away.publicKey,
            lanAddresses: ['192.168.1.${100 + i}:8443'],
          ),
        );
      }
      expect(many.addresses.length, PairedHub.maxAddresses);
      expect(many.addresses.first, const HubAddress('192.168.1.109'));
      expect(many.helperUrl, isNull);
    });
  });

  group('probe', () {
    Future<(int, Object?)> Function(HubAddress, RequestOptions) answering(
      Map<HubAddress, Duration> delays,
    ) => (a, o) async {
      final d = delays[a];
      if (d == null) throw down(o);
      await Future<void>.delayed(d);
      return (200, fixture('hub.json'));
    };

    HubClientFactory clients(Handler h) =>
        (a, {token}) => HubClient(
          address: a,
          pin: fp,
          dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
            ..httpClientAdapter = FakeAdapter(a, h),
        );

    test('the LAN wins over a faster VPN within the grace', () async {
      final r = await probeHub(
        [lan, vpn],
        clients(
          answering({
            lan: const Duration(milliseconds: 200),
            vpn: Duration.zero,
          }),
        ),
        preferred: (a) => a != vpn,
      );
      expect(r.valueOrNull?.$1, lan);
    });

    test('the VPN once the LAN fails or misses the grace', () async {
      final failed = await probeHub(
        [lan, vpn],
        clients(answering({vpn: const Duration(milliseconds: 50)})),
        preferred: (a) => a != vpn,
      );
      expect(failed.valueOrNull?.$1, vpn);
      final watch = Stopwatch()..start();
      final slow = await probeHub(
        [lan, vpn],
        clients(
          answering({lan: const Duration(seconds: 3), vpn: Duration.zero}),
        ),
        preferred: (a) => a != vpn,
        grace: const Duration(milliseconds: 100),
      );
      expect(slow.valueOrNull?.$1, vpn);
      expect(watch.elapsed, lessThan(const Duration(seconds: 2)));
    });
  });

  group('repository', () {
    test("learns the hub's VPN addresses and helper", () async {
      final learned = <PairedHub>[];
      final r = repo(
        away,
        (a, o) async => (200, fixture('hub.json')),
        learned: learned.add,
      );
      expect((await r.hub()).isOk, isTrue);
      expect(learned.single.vpnAddresses, [vpn, magic]);
      expect(learned.single.helperUrl, 'https://helper.example.net');
      expect(r.pairedHub, learned.single);
      expect(r.rendezvous?.host, 'helper.example.net');
      expect(r.rendezvous?.scheme, 'wss');
      // Nothing new the second time.
      await r.hub();
      expect(learned, hasLength(1));
      await r.dispose();
    });

    test('LAN down: the VPN, direct and without the helper', () async {
      var opened = 0;
      final connected = <String>[];
      final r = repo(
        away,
        (a, o) async {
          if (a == lan) throw down(o);
          return (200, o.path == '/v1/hub' ? fixture('hub.json') : null);
        },
        connector: (uri) async {
          connected.add(uri.host);
          if (uri.host == lan.host) throw const SocketException('no route');
          return FakeConnection();
        },
        openRemote: (_) {
          opened++;
          throw StateError('the VPN should have been enough');
        },
        defaultHelperUrl: 'https://helper.test',
      );
      final online = r.updates.firstWhere(
        (u) => u is LinkChanged && u.link == HubLink.online,
      );
      r.connect();
      await online;
      // The launch's race found it: the dead address isn't tried first.
      expect(connected, [vpn.host]);
      expect(r.route, HubRoute.vpn);
      expect(r.isRemote, isTrue, reason: 'away from home for presence');
      expect(r.iceServers, isEmpty, reason: 'host candidates over the VPN');
      expect(opened, 0);
      await r.dispose();
    });

    test('the helper comes from the hub, else the build', () async {
      final targets = <RemoteTarget>[];
      Future<RemoteSession> record(RemoteTarget t) async {
        targets.add(t);
        throw StateError('no peer in this test');
      }

      final own = repo(
        PairedHub(
          id: away.id,
          name: away.name,
          addresses: away.addresses,
          helperUrl: 'https://helper.example.net',
          fingerprint: away.fingerprint,
          publicKey: away.publicKey,
          deviceId: away.deviceId,
          role: away.role,
          pairedAt: away.pairedAt,
        ),
        (a, o) async => throw down(o),
        openRemote: record,
        defaultHelperUrl: 'https://cloud.camstead.example',
      );
      await own.cameras();
      expect(targets.single.rendezvous.host, 'helper.example.net');
      await own.dispose();

      final fallback = repo(
        away,
        (a, o) async => throw down(o),
        openRemote: record,
        defaultHelperUrl: 'https://cloud.camstead.example',
      );
      await fallback.cameras();
      expect(targets.last.rendezvous.host, 'cloud.camstead.example');
      await fallback.dispose();

      final none = repo(
        away,
        (a, o) async => throw down(o),
        openRemote: record,
      );
      expect(none.rendezvous, isNull);
      await none.cameras();
      expect(targets, hasLength(2), reason: 'no helper, no remote attempt');
      await none.dispose();
    });

    test('TURN credentials are fetched at home and used away', () async {
      final ice = MemoryIce();
      final now = DateTime.utc(2026, 10, 4, 20);
      final at = Clock.fixed(now);
      var asked = 0;
      final r = repo(
        away,
        (a, o) async {
          if (o.path == '/v1/ice') {
            asked++;
            return (200, fixture('ice_config.json'));
          }
          return (200, fixture('hub.json'));
        },
        connector: (_) async => FakeConnection(),
        ice: ice,
        clock: at,
      );
      final online = r.updates.firstWhere(
        (u) => u is LinkChanged && u.link == HubLink.online,
      );
      r.connect();
      await online;
      await Future<void>.delayed(const Duration(milliseconds: 50));
      expect(asked, 1);
      expect(ice.saved[away.id]?.iceServers, hasLength(2));
      expect(r.remoteIceServers[1]['username'], isNotNull);
      await r.dispose();

      // Later, away: the saved ones, until they end.
      final later = repo(
        away,
        (a, o) async => throw down(o),
        ice: ice,
        clock: Clock.fixed(now.add(const Duration(hours: 1))),
      );
      await Future<void>.delayed(Duration.zero);
      expect(later.remoteIceServers[1]['credential'], isNotNull);
      await later.dispose();
      final expired = repo(
        away,
        (a, o) async => throw down(o),
        ice: ice,
        clock: Clock.fixed(now.add(const Duration(days: 30))),
      );
      await Future<void>.delayed(Duration.zero);
      expect(expired.remoteIceServers, remoteStunServers);
      await expired.dispose();
    });
  });

  group('store', () {
    test('keeps VPN addresses, helper and TURN credentials', () async {
      final db = AppDatabase.memory();
      final secrets = MemorySecretStore();
      final store = HubStore(dao: db.hubsDao, secrets: secrets);
      await store.save(away, 'tok');
      final learned = away.withReach(
        HubInfo.fromJson(fixture('hub.json') as Map<String, dynamic>),
      );
      await store.setReach(learned);
      final back = (await store.all()).single;
      expect(back.vpnAddresses, [vpn, magic]);
      expect(back.helperUrl, 'https://helper.example.net');
      final config = IceConfig.fromJson(
        fixture('ice_config.json') as Map<String, dynamic>,
      );
      await store.write(away.id, config);
      expect(await store.read(away.id), config);
      await store.remove(away.id);
      expect(await store.read(away.id), isNull);
      await db.close();
    });

    test('a database from before phase 2b upgrades', () async {
      final db = AppDatabase(
        NativeDatabase.memory(
          setup: (raw) {
            raw
              ..execute(
                'CREATE TABLE paired_hubs (id TEXT NOT NULL PRIMARY KEY, '
                'name TEXT NOT NULL, addresses TEXT NOT NULL, '
                'fingerprint TEXT NOT NULL, public_key TEXT NOT NULL, '
                'device_id TEXT NOT NULL, role TEXT NOT NULL, '
                'last_address TEXT NULL, paired_at INTEGER NOT NULL)',
              )
              ..execute(
                'CREATE TABLE cached_cameras (hub_id TEXT NOT NULL, '
                'id TEXT NOT NULL, position INTEGER NOT NULL, '
                'json TEXT NOT NULL, updated_at INTEGER NOT NULL, '
                'PRIMARY KEY (hub_id, id))',
              )
              ..execute(
                "INSERT INTO paired_hubs VALUES ('h1', 'Home', "
                "'[\"192.168.1.76:8443\"]', '$fp', 'pk', 'd1', 'owner', "
                "NULL, '2026-10-04T00:00:00.000Z')",
              )
              ..execute('PRAGMA user_version = 1');
          },
        ),
      );
      final store = HubStore(dao: db.hubsDao, secrets: MemorySecretStore());
      final hub = (await store.all()).single;
      expect(hub.addresses, [lan]);
      expect(hub.vpnAddresses, isEmpty);
      expect(hub.helperUrl, isNull);
      expect(
        await db
            .customSelect('PRAGMA user_version')
            .getSingle()
            .then((r) => r.read<int>('user_version')),
        2,
      );
      await db.close();
    });
  });
}
