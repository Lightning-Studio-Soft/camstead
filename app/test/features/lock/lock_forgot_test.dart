import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/account/data/account_tokens.dart';
import 'package:camstead/features/account/data/cloud_api.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/features/lock/lock_module.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/data/pending_pair_watcher.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/fakes.dart';
import '../pairing/pair_flow_fake.dart';

PairedHub _hub(String id) => PairedHub(
  id: id,
  name: id,
  addresses: const [],
  fingerprint: fakeB64,
  publicKey: fakeB64,
  deviceId: 'd1',
  role: HubRole.owner,
  pairedAt: testNow,
);

/// "Forgot it?" on the lock: the hub inside the app goes too, or setting
/// Phone only up again would show every camera without the lock.
void main() {
  late HubSessions sessions;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    sessions = GetIt.I<HubSessions>();
  });
  tearDown(GetIt.I.reset);

  Future<void> phoneHub(FakePhoneHub phone) async {
    await GetIt.I.unregister<PhoneHub>();
    GetIt.I.registerSingleton<PhoneHub>(phone);
  }

  test(
    "Phone only: the hubs are forgotten and this phone's hub erased",
    () async {
      final phone = FakePhoneHub()..hubId = 'phone-hub';
      await phoneHub(phone);
      await sessions.addPaired(_hub('phone-hub'), 'token');
      await forgetForLock(GetIt.I);
      expect(sessions.hasHub, isFalse);
      expect(phone.calls, contains('erase'));
    },
  );

  test('with only a home hub, nothing on the phone is erased', () async {
    final phone = FakePhoneHub()..hubId = null;
    await phoneHub(phone);
    await sessions.addPaired(_hub('home-hub'), 'token');
    await forgetForLock(GetIt.I);
    expect(sessions.hasHub, isFalse);
    expect(phone.calls, isNot(contains('erase')));
  });

  test('signs out account tokens and clears pending pair requests', () async {
    final secrets = MemorySecretStore();
    final clock = GetIt.I<AppClock>().clock;
    final tokens = AccountTokens(
      secrets: secrets,
      refreshDio: Dio(),
      clock: clock,
    );
    await tokens.save(
      AccountSession(
        accessToken: 'at',
        accessTokenExpiresAt: testNow.add(const Duration(minutes: 15)),
        refreshToken: 'sid.secret',
        account: Account(id: 'u1', createdAt: testNow),
      ),
    );
    GetIt.I.registerSingleton<CloudApi>(CloudApi(dio: Dio(), tokens: tokens));
    final flow = FakePairFlow(saved: pendingPair());
    final watcher = PendingPairWatcher(flow)..watch();
    GetIt.I
      ..registerSingleton<PairFlow>(flow)
      ..registerSingleton(watcher);

    await forgetForLock(GetIt.I);

    expect(await tokens.current(), isNull);
    expect(flow.saved, isNull);
  });
}
