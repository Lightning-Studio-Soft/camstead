import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/network/network_reconnect.dart';
import 'package:camstead/core/network/network_watch.dart';
import 'package:camstead/core/network/phone_network.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/fakes.dart';
import 'network_watch_test.dart' show FakeNetworkSource;

/// The retry trigger (ADR 0048): a settled network change reaches the hub
/// inside the app (it tries its cameras again now) and the active hub's
/// link; no network, nothing to try.
void main() {
  late AppDatabase db;
  late HubSessions sessions;
  late FakeHubRepository active;
  late FakePhoneHub phone;
  late FakeNetworkSource source;
  late NetworkWatch watch;
  late NetworkReconnect reconnect;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    db = AppDatabase.memory();
    active = fakeHub();
    sessions = HubSessions(
      store: HubStore(dao: db.hubsDao, secrets: MemorySecretStore()),
      prefs: await LocalPrefs.open(),
      open: (
        hub,
        token, {
        required onAddressChanged,
        required onUnauthorized,
        required onReachChanged,
      }) => active,
      openDemo: fakeHub,
    );
    await sessions.addPaired(
      PairedHub(
        id: 'phone-hub',
        name: 'Home',
        addresses: const [HubAddress('127.0.0.1:47443')],
        fingerprint: fakeB64,
        publicKey: fakeB64,
        deviceId: 'd1',
        role: HubRole.owner,
        pairedAt: testNow,
      ),
      'token',
    );
    phone = FakePhoneHub()..hubId = 'phone-hub';
    source = FakeNetworkSource(PhoneNetwork.mobile);
    watch = NetworkWatch(source: source, settle: Duration.zero);
    await watch.start();
    reconnect = NetworkReconnect(watch: watch, phone: phone, sessions: sessions)
      ..start();
  });
  tearDown(() async {
    await reconnect.dispose();
    await watch.dispose();
    await db.close();
  });

  Future<void> settle() =>
      Future<void>.delayed(const Duration(milliseconds: 20));

  test(
    'back on Wi-Fi: the hub inside the app and the link try again',
    () async {
      source.report(PhoneNetwork.wifi);
      await settle();
      expect(phone.calls, ['networkChanged']);
      expect(active.networkChanges, 1);
    },
  );

  test('no network: nothing to try', () async {
    source.report(PhoneNetwork.none);
    await settle();
    expect(phone.calls, isEmpty);
    expect(active.networkChanges, 0);
  });

  test(
    'back in front: its port is checked first (iOS), then the cameras',
    () async {
      watch.resumed();
      await settle();
      expect(phone.calls, ['revive', 'networkChanged']);
      expect(active.networkChanges, 1);
    },
  );

  test('back in front: the link is hurried at once, before the network '
      'settles, with a head start for home', () {
    watch.resumed();
    expect(active.hurried, [HubRepository.homeHeadStart]);
    expect(active.networkChanges, 0);
  });

  test('with no hub inside the app, only the link', () async {
    phone.hubId = null;
    source.report(PhoneNetwork.wifi);
    await settle();
    expect(phone.calls, isEmpty);
    expect(active.networkChanges, 1);
  });
}
