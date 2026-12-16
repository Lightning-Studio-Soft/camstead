import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/pairing/data/move_to_hub.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/fakes.dart';
import 'move_fakes.dart';

PairedHub _hub(String id, {HubRole role = HubRole.owner}) => PairedHub(
  id: id,
  name: id == 'phone-hub' ? 'Home' : 'Home hub',
  addresses: const [],
  fingerprint: fakeB64,
  publicKey: fakeB64,
  deviceId: 'd1',
  role: role,
  pairedAt: testNow,
);

const AddCameraRequest _garden = movingGarden;

/// A camera the new hub refuses (the fake hub: a wrong password).
const _porch = AddCameraRequest(
  host: '192.0.2.157',
  username: 'admin',
  password: 'wrong',
  name: 'Porch',
  moved: MovedCamera(id: 'porch-on-phone', info: {}),
);

void main() {
  late FakePhoneHub phone;
  late HubSessions sessions;
  late Map<String, MovingHub> hubs;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    hubs = {};
    await registerScreenDeps(
      prefs: await LocalPrefs.open(),
      openHub: (h) => hubs.putIfAbsent(h.id, MovingHub.new),
    );
    sessions = GetIt.I<HubSessions>();
    phone = FakePhoneHub()..hubId = 'phone-hub';
    await sessions.addPaired(_hub('phone-hub'), 'token');
  });
  tearDown(GetIt.I.reset);

  MoveToHub move() => MoveToHub(phoneHub: phone, sessions: sessions);

  test('nothing to move while the phone hub is the one showing', () async {
    phone.cameras = const [_garden];
    expect(await move().camerasToMove(), 0);
  });

  test('a viewer of the new hub is offered nothing', () async {
    phone.cameras = const [_garden];
    await sessions.addPaired(_hub('home-hub', role: HubRole.viewer), 't');
    expect(await move().camerasToMove(), 0);
  });

  test('every camera moves, then the phone hub is erased', () async {
    phone.cameras = const [_garden];
    await sessions.addPaired(_hub('home-hub'), 't');
    expect(await move().camerasToMove(), 1);
    final r = await move().move();
    expect((r.moved, r.complete), (1, true));
    expect(phone.calls, contains('erase'));
    expect(sessions.hubs.map((h) => h.id), ['home-hub']);
    expect(sessions.activeHub?.id, 'home-hub');
  });

  test('each camera goes with what the phone hub knew of it', () async {
    phone.cameras = const [_garden];
    await sessions.addPaired(_hub('home-hub'), 't');
    await move().move();
    // A hub keeps a moved camera that's turned off from it (ADR 0018).
    expect(hubs['home-hub']!.added.single.moved?.id, 'garden-on-phone');
  });

  test('one camera failing: the others leave the phone, it stays', () async {
    phone.cameras = const [_garden, _porch];
    await sessions.addPaired(_hub('home-hub'), 't');
    final r = await move().move();
    expect(r.moved, 1);
    expect(r.failed.map((f) => (f.name, f.failure.code)), [
      ('Porch', 'camera_auth_failed'),
    ]);
    expect(r.complete, isFalse);
    // Garden isn't left on both hubs; Porch keeps the phone hub running.
    expect(hubs['phone-hub']!.removed, ['garden-on-phone']);
    expect(phone.calls, isNot(contains('erase')));
    expect(
      sessions.hubs.map((h) => h.id),
      containsAll(['phone-hub', 'home-hub']),
    );
  });

  test('a camera the new hub already has counts as moved', () async {
    phone.cameras = const [_garden, _porch];
    await sessions.addPaired(_hub('home-hub'), 't');
    expect((await move().move()).moved, 1);
    phone.cameras = const [_garden];
    final again = await move().move();
    expect(
      hubs['home-hub']!.added.where((a) => a.name == 'Garden'),
      hasLength(2),
    );
    expect((again.moved, again.complete), (1, true));
    expect(phone.calls, contains('erase'));
  });
}
