import 'dart:convert';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/homes/data/rejoin_repository.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../core/hub/real_hub_repository_test.dart'
    show FakeAdapter, Handler, down, fixture;
import '../../helpers/fakes.dart';
import 'homes_fakes.dart';

void main() {
  late AppDatabase db;
  late MemorySecretStore secrets;
  late HubSessions sessions;
  late FakeHomesRepository homes;
  late DeviceIdentity identity;
  final home = fixtureHomes.single;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    db = AppDatabase.memory();
    secrets = MemorySecretStore();
    sessions = HubSessions(
      store: HubStore(dao: db.hubsDao, secrets: secrets),
      prefs: await LocalPrefs.open(),
      open: (
        hub,
        token, {
        required onAddressChanged,
        required onUnauthorized,
        required onReachChanged,
      }) => fakeHub(role: hub.role),
      openDemo: fakeHub,
    );
    homes = FakeHomesRepository();
    identity = DeviceIdentity(
      secrets: MemorySecretStore(),
      deviceName: () async => 'Pixel 9',
      platform: 'android',
    );
  });
  tearDown(() => db.close());

  RejoinRepository repo(Handler handler) => RejoinRepository(
    identity: identity,
    sessions: sessions,
    homes: homes,
    clock: testClock,
    clientFor: (a, pin) {
      expect(pin, home.certFingerprint, reason: "the home's pinned cert");
      return HubClient(
        address: a,
        pin: pin,
        dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
          ..httpClientAdapter = FakeAdapter(a, handler),
      );
    },
  );

  test("at home: a token for this phone's key, then the hub pairs it "
      'as owner', () async {
    Map<String, dynamic>? sent;
    final r = await repo((a, o) async {
      if (o.path == '/v1/hub') return (200, fixture('hub.json'));
      expect(o.path, '/v1/rejoin');
      expect(o.headers.containsKey('Authorization'), isFalse);
      sent = (o.data as Map).cast();
      return (200, fixture('pair_response.json'));
    }).rejoin(home);
    final hub = r.valueOrNull!;
    final key = await identity.publicKey();
    expect(homes.calls, ['rejoin ${home.hubId} $key']);
    expect(sent, {
      'token': homes.token.valueOrNull!.token,
      'deviceName': 'Pixel 9',
      'platform': 'android',
      'publicKey': key,
    });
    expect(hub.role, HubRole.owner);
    expect(hub.fingerprint, home.certFingerprint);
    expect(hub.lastAddress, const HubAddress('192.168.1.76'));
    expect(sessions.activeHub?.id, home.hubId);
    expect(
      await secrets.read(HubStore.tokenKey(hub.id)),
      'A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8S9t0U1v',
    );
  });

  test('away from home: nothing answers, no token is asked', () async {
    final r = await repo((a, o) async => throw down(o)).rejoin(home);
    expect(r.failureOrNull?.code, 'not_home');
    expect(homes.calls, isEmpty);
    expect(sessions.hasHub, isFalse);
  });

  test('another hub at the address is refused', () async {
    final other = jsonDecode(jsonEncode(fixture('hub.json'))) as Map;
    other['publicKey'] = 'c29tZW9uZS1lbHNlcy1rZXktMDAwMDAwMDAwMDAwMDA';
    final r = await repo((a, o) async => (200, other)).rejoin(home);
    expect(r.failureOrNull?.kind, FailureKind.hubMismatch);
    expect(homes.calls, isEmpty);
  });

  test('the cloud refusing a token stops there', () async {
    homes.token = const Err(AppFailure(FailureKind.notFound, status: 404));
    var rejoined = false;
    final r = await repo((a, o) async {
      if (o.path == '/v1/rejoin') rejoined = true;
      return (200, fixture('hub.json'));
    }).rejoin(home);
    expect(r.failureOrNull?.kind, FailureKind.notFound);
    expect(rejoined, isFalse);
  });

  for (final (status, code) in [(401, 'rejoin_refused'), (403, 'not_home')]) {
    test('the hub says $code: not paired', () async {
      final r = await repo((a, o) async {
        if (o.path == '/v1/hub') return (200, fixture('hub.json'));
        return (
          status,
          {
            'error': {'code': code, 'message': 'no'},
          },
        );
      }).rejoin(home);
      expect(r.failureOrNull?.code, code);
      expect(sessions.hasHub, isFalse);
    });
  }
}
