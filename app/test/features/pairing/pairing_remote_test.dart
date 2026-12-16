import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/remote/remote_pair.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../core/hub/real_hub_repository_test.dart'
    show FakeAdapter, down, fixture;
import '../../helpers/fakes.dart';

const _key = 'Zm9vYmFyYmF6cXV4Zm9vYmFyYmF6cXV4Zm9vYmFyYmE';

void main() {
  late AppDatabase db;
  late MemorySecretStore secrets;
  late LocalPrefs prefs;
  late HubSessions sessions;
  void Function(PairedHub)? reach;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    db = AppDatabase.memory();
    secrets = MemorySecretStore();
    sessions = HubSessions(
      store: HubStore(dao: db.hubsDao, secrets: secrets),
      prefs: prefs,
      open:
          (
            hub,
            token, {
            required onAddressChanged,
            required onUnauthorized,
            required onReachChanged,
          }) {
            reach = onReachChanged;
            return fakeHub(role: hub.role);
          },
      openDemo: fakeHub,
    );
  });
  tearDown(() => db.close());

  PairingRepository repo({RemotePairer? remote}) => PairingRepository(
    identity: DeviceIdentity(secrets: MemorySecretStore()),
    sessions: sessions,
    clock: testClock,
    // Nothing on the home network answers: away from home.
    clientFor: (a, pin) => HubClient(
      address: a,
      pin: pin,
      dio: Dio(BaseOptions(baseUrl: a.baseUri.toString()))
        ..httpClientAdapter = FakeAdapter(a, (a, o) async => throw down(o)),
    ),
    pairRemotely: remote,
  );

  const plain =
      'camstead://pair?v=1&h=0192a8f0-0000-7000-8000-000000000001&n=Home'
      '&a=192.168.1.76:8443&fp=AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE'
      '&c=q83vEjRWeJq83vEjRWeJq83vEjRWeJq83vEjRWeJq80';
  final invite = PairLink.parse(
    'camstead://pair?v=1&h=0192a8f0-0000-7000-8000-000000000001&n=Home'
    '&a=192.168.1.76:8443&fp=AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE'
    '&c=q83vEjRWeJq83vEjRWeJq83vEjRWeJq83vEjRWeJq80&k=$_key'
    '&r=https%3A%2F%2Fhelper.test',
  );

  test('an invite opened away from home pairs through the helper', () async {
    PairLink? asked;
    final r = await repo(
      remote: (link) async {
        asked = link;
        return Ok(
          RemotePairResult(
            deviceId: 'new-device',
            role: HubRole.viewer,
            hub: HubInfo.fromJson(fixture('hub.json') as Map<String, dynamic>),
            token: 'phone-chosen-token',
          ),
        );
      },
    ).pair(invite);
    expect(asked, invite);
    final hub = r.valueOrNull!;
    expect(hub.role, HubRole.viewer);
    expect(hub.deviceId, 'new-device');
    expect(hub.fingerprint, invite.fingerprint);
    expect(sessions.activeHub?.id, hub.id);
    expect(await secrets.read(HubStore.tokenKey(hub.id)), 'phone-chosen-token');
  });

  test('without the key and helper it stays "nothing answers"', () async {
    var called = false;
    final r = await repo(
      remote: (_) async {
        called = true;
        return const Err(AppFailure(FailureKind.unknown));
      },
    ).pair(PairLink.parse(plain));
    expect(called, isFalse);
    expect(r.failureOrNull?.kind, FailureKind.offline);
  });

  test('a new role from the hub is kept and the screens rebuild', () async {
    final hub = (await repo(
      remote: (_) async => Ok(
        RemotePairResult(
          deviceId: 'new-device',
          role: HubRole.member,
          hub: HubInfo.fromJson(fixture('hub.json') as Map<String, dynamic>),
          token: 't',
        ),
      ),
    ).pair(invite)).valueOrNull!;
    final before = sessions.generation;
    reach!(hub.withRole(HubRole.guest));
    await Future<void>.delayed(const Duration(milliseconds: 20));
    expect(sessions.activeHub?.role, HubRole.guest);
    expect(sessions.active?.role, HubRole.guest);
    expect(sessions.generation, greaterThan(before));
    // Saved: a restart keeps it.
    final stored = await HubStore(dao: db.hubsDao, secrets: secrets).all();
    expect(stored.single.role, HubRole.guest);
  });
}
