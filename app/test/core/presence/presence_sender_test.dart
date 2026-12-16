import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/presence/home_fence.dart';
import 'package:camstead/core/presence/presence_sender.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:clock/clock.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../hub/real_hub_repository_test.dart'
    show FakeAdapter, Handler, down, home;

void main() {
  late LocalPrefs prefs;
  late MemorySecretStore secrets;
  final requests = <String>[];
  final remote = <bool>[];

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    secrets = MemorySecretStore();
    requests.clear();
    remote.clear();
  });

  PresenceSender sender(Handler handler, {bool withRemote = true}) {
    final hubId = home.id;
    return PresenceSender(
      prefs: prefs,
      secrets: secrets,
      clock: Clock.fixed(DateTime.utc(2026, 10, 9, 3)),
      rendezvousUrl: '',
      clientFor: (address, pin, token) {
        expect(pin, home.fingerprint);
        expect(token, 'tok');
        return HubClient(
          address: address,
          pin: pin,
          dio: Dio(BaseOptions(baseUrl: address.baseUri.toString()))
            ..httpClientAdapter = FakeAdapter(address, (a, o) {
              requests.add('${o.method} $a${o.path} ${o.data}');
              return handler(a, o);
            }),
        );
      },
      remote: withRemote
          ? (hub, {required home}) async {
              expect(hub.id, hubId);
              remote.add(home);
              return const Ok(null);
            }
          : null,
    );
  }

  Future<void> fence() async {
    await secrets.write(HubStore.tokenKey(home.id), 'tok');
    await HomeFence(hub: home, latitude: 38.72, longitude: -9.14).save(prefs);
  }

  test('the fence keeps what the background needs to reach the hub', () async {
    final hub = home.copyWith(lastAddress: home.addresses.last);
    await HomeFence(hub: hub, latitude: 38.72, longitude: -9.14).save(prefs);
    final back = HomeFence.read(prefs, home.id)!;
    expect(back.hub, hub);
    expect(
      (back.latitude, back.longitude, back.radiusMeters),
      (38.72, -9.14, 150.0),
    );
    await HomeFence.clear(prefs, home.id);
    expect(HomeFence.read(prefs, home.id), isNull);
  });

  test(
    'the fence follows the VPN addresses and helper the hub reports',
    () async {
      await HomeFence(hub: home, latitude: 38.72, longitude: -9.14).save(prefs);
      final learned = PairedHub(
        id: home.id,
        name: home.name,
        addresses: home.addresses,
        vpnAddresses: const [HubAddress('100.101.102.103')],
        helperUrl: 'https://helper.example.net',
        fingerprint: home.fingerprint,
        publicKey: home.publicKey,
        deviceId: home.deviceId,
        role: home.role,
        pairedAt: home.pairedAt,
      );
      await HomeFence.refreshHub(prefs, learned);
      final back = HomeFence.read(prefs, home.id)!;
      expect(back.hub, learned);
      expect(back.latitude, 38.72);
      // No fence, nothing written.
      await HomeFence.clear(prefs, home.id);
      await HomeFence.refreshHub(prefs, learned);
      expect(HomeFence.read(prefs, home.id), isNull);
    },
  );

  test('the VPN after the home network, before the rendezvous', () async {
    await secrets.write(HubStore.tokenKey(home.id), 'tok');
    final hub = PairedHub(
      id: home.id,
      name: home.name,
      addresses: const [HubAddress('192.168.1.76')],
      vpnAddresses: const [HubAddress('100.101.102.103')],
      fingerprint: home.fingerprint,
      publicKey: home.publicKey,
      deviceId: home.deviceId,
      role: home.role,
      pairedAt: home.pairedAt,
    );
    await HomeFence(hub: hub, latitude: 0, longitude: 0).save(prefs);
    final r = await sender((a, o) async {
      if (a.host == '192.168.1.76') throw down(o);
      return (204, null);
    }).send(home.id, home: false);
    expect(r.isOk, isTrue);
    expect(requests.last, startsWith('PUT 100.101.102.103:8443/'));
    expect(remote, isEmpty);
  });

  test('the home network first', () async {
    await fence();
    final r = await sender((a, o) async => (204, null))
        .send(home.id, home: false);
    expect(r.isOk, isTrue);
    expect(requests, [
      'PUT ${home.orderedAddresses.first}/v1/devices/current/presence {home: false}',
    ]);
    expect(remote, isEmpty);
  });

  test('every LAN address, then the rendezvous', () async {
    await fence();
    final r = await sender((a, o) async => throw down(o))
        .send(home.id, home: true);
    expect(r.isOk, isTrue);
    expect(requests, hasLength(home.addresses.length));
    expect(remote, [true]);
  });

  test('a refusal on the LAN is final', () async {
    await fence();
    final r = await sender(
      (a, o) async => (
        401,
        {
          'error': {'code': 'unauthorized', 'message': ''},
        },
      ),
    ).send(home.id, home: false);
    expect(r.failureOrNull?.kind, FailureKind.unauthorized);
    expect(remote, isEmpty);
  });

  test('no route: offline without a rendezvous', () async {
    await fence();
    final r = await sender(
      (a, o) async => throw down(o),
      withRemote: false,
    ).send(home.id, home: false);
    expect(r.failureOrNull?.kind, FailureKind.offline);
  });

  test('nothing to send without a fence or a token', () async {
    expect(
      (await sender(
        (a, o) async => (204, null),
      ).send(home.id, home: false)).failureOrNull?.code,
      'no_fence',
    );
    await HomeFence(hub: home, latitude: 0, longitude: 0).save(prefs);
    expect(
      (await sender(
        (a, o) async => (204, null),
      ).send(home.id, home: false)).failureOrNull?.kind,
      FailureKind.unauthorized,
    );
    expect(requests, isEmpty);
  });
}
