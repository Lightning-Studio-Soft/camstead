import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_bridges.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// A demo hub that keeps what it was asked.
class _Recording extends FakeHubRepository {
  _Recording() : super(clock: testClock, bundle: DiskBundle());
  final requests = <AddCameraRequest>[];

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) {
    requests.add(request);
    return super.addCamera(request);
  }
}

String _id(int n) =>
    '0192a8f0-0000-7000-8000-${(DemoBridges.firstId + n).toRadixString(16).padLeft(12, '0')}';

/// Bridges (ADR 0074 to 0078) and the LAN protocols (ADR 0079 to 0081) in
/// Add camera: each line goes to the brand's form with its setup line and
/// its own words (a server's address, Home Assistant's token, the TP-Link
/// email, the DoorBird user), a server's cameras come as channels, a Kasa
/// camera and a DoorBird are added at once.
void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDown(GetIt.I.reset);

  Future<AddCameraCubit> at(_Recording hub, String brand, String id) async {
    final c = AddCameraCubit(hub);
    await c.discover();
    await c.other();
    c.chooseBrand(c.state.catalog!.names.firstWhere((n) => n.name == brand));
    if (c.state.step == AddStep.lines) {
      c.choosePreset(
        c.state.catalogBrand!.presets.firstWhere((p) => p.id == id),
      );
    }
    return c;
  }

  for (final (brand, id) in [
    ('Home Assistant', 'home-assistant'),
    ('Synology', 'synology-surveillance'),
    ('Frigate', 'frigate'),
    ('Blue Iris', 'blue-iris'),
    ('TP-Link Kasa', 'kasa'),
    ('DoorBird', 'doorbird'),
    ('ESeeCloud', 'eseecloud'),
  ]) {
    test('$brand: the brand form, with its setup line', () async {
      final c = await at(_Recording(), brand, id);
      addTearDown(c.close);
      expect(c.state.step, AddStep.preset);
      expect(c.state.preset!.id, id);
      expect(c.state.preset!.setup, hasLength(1));
    });
  }

  test('Home Assistant: a token, then its cameras as channels', () async {
    final hub = _Recording();
    final c = await at(hub, 'Home Assistant', 'home-assistant');
    addTearDown(c.close);
    expect(c.state.preset!.token, isTrue);
    await c.submitPreset(
      address: 'homeassistant.local:8123',
      username: '',
      password: ' ',
    );
    expect(c.state.failure?.code, 'no_key');
    expect(hub.requests, isEmpty);
    await c.submitPreset(
      address: 'homeassistant.local:8123',
      username: '',
      password: 'wrong',
    );
    expect(c.state.failure?.code, 'camera_auth_failed');
    await c.submitPreset(
      address: 'homeassistant.local:8123',
      username: '',
      password: 'demo-long-lived-token',
    );
    expect(hub.requests.last.toJson(), {
      'host': 'homeassistant.local:8123',
      'username': 'api-key',
      'password': 'demo-long-lived-token',
      'preset': 'home-assistant',
    });
    expect(c.state.step, AddStep.channels);
    expect(c.state.device!.name, 'Home Assistant');
    expect(c.state.toString(), isNot(contains('demo-long-lived-token')));
    await c.addChannels();
    expect(c.state.step, AddStep.done);
    expect(c.state.added.map((a) => (a.id, a.name, a.brand)), [
      (_id(0), 'Front door', 'homeassistant'),
      (_id(1), 'Garden', 'homeassistant'),
    ]);
    for (final r in hub.requests.skip(3)) {
      expect((r.brand, r.preset), ('homeassistant', null));
    }
  });

  test('ESeeCloud: admin by default, a recorder whose inputs are '
      'channels', () async {
    final hub = _Recording();
    final c = await at(hub, 'ESeeCloud', 'eseecloud');
    addTearDown(c.close);
    expect(c.state.preset!.defaultUser, 'admin');
    await c.submitPreset(
      address: '192.168.1.70',
      username: 'admin',
      password: 'demo-dvr',
    );
    expect(c.state.step, AddStep.channels);
    expect(c.state.device!.channels.map((x) => x.name), [
      'Channel 1',
      'Channel 2',
      'Channel 3',
      'Channel 4',
    ]);
    c
      ..toggle(0)
      ..toggle(2);
    await c.addChannels();
    expect(c.state.added.map((a) => a.name), ['Channel 2', 'Channel 4']);
    expect(hub.requests.skip(1).map((r) => (r.brand, r.channel)), [
      ('bubble', 1),
      ('bubble', 3),
    ]);
  });

  test('a Kasa camera and a DoorBird are added at once', () async {
    final hub = _Recording();
    final c = await at(hub, 'TP-Link Kasa', 'kasa');
    addTearDown(c.close);
    await c.submitPreset(
      address: '192.168.1.80',
      username: 'you@example.com',
      password: 'demo-tp-link',
    );
    expect(c.state.step, AddStep.done);
    expect(
      (c.state.camera!.brand, c.state.camera!.model),
      ('kasa', 'KC120(US)'),
    );
    final d = await at(hub, 'DoorBird', 'doorbird');
    addTearDown(d.close);
    await d.submitPreset(
      address: '192.168.1.81',
      username: 'abcdef0001',
      password: 'demo-doorbird',
    );
    expect(d.state.step, AddStep.done);
    expect(d.state.camera!.capabilities.talk, isTrue);
    expect(d.state.camera!.capabilities.detections, [
      Detection.visitor,
      Detection.motion,
    ]);
    // The same door station twice: already added.
    final again = await at(hub, 'DoorBird', 'doorbird');
    addTearDown(again.close);
    await again.submitPreset(
      address: '192.168.1.81',
      username: 'abcdef0001',
      password: 'demo-doorbird',
    );
    expect(again.state.failure?.code, 'already_added');
  });

  Future<AddCameraCubit> form(
    WidgetTester tester,
    String brand,
    String id,
  ) async {
    final c = await at(_Recording(), brand, id);
    await tester.pumpWidget(
      themedApp(
        BlocProvider<AddCameraCubit>.value(
          value: c,
          child: const AddCameraView(),
        ),
      ),
    );
    await tester.pumpAndSettle();
    return c;
  }

  testWidgets("Home Assistant's form: its server and a token, no user", (
    tester,
  ) async {
    final c = await form(tester, 'Home Assistant', 'home-assistant');
    addTearDown(c.close);
    expect(find.text('Server address'), findsOneWidget);
    expect(find.text('Access token'), findsOneWidget);
    expect(find.byKey(const Key('add.presetUser')), findsNothing);
    await tester.tap(find.byKey(const Key('add.presetSubmit')));
    await tester.pumpAndSettle();
    expect(find.text('Server address'), findsOneWidget);
    await tester.enterText(
      find.byKey(const Key('add.presetAddress')),
      '192.168.1.10:8123',
    );
    await tester.tap(find.byKey(const Key('add.presetSubmit')));
    await tester.pumpAndSettle();
    expect(find.text('Paste a token'), findsOneWidget);
    await tester.enterText(
      find.byKey(const Key('add.presetPassword')),
      'wrong',
    );
    await tester.tap(find.byKey(const Key('add.presetSubmit')));
    await tester.pumpAndSettle(const Duration(seconds: 1));
    expect(find.text('Token refused'), findsOneWidget);
  });

  testWidgets("the servers' and the LAN protocols' own words", (tester) async {
    for (final (brand, id, user, password) in [
      ('Synology', 'synology-surveillance', 'Server user', 'Password'),
      ('TP-Link Kasa', 'kasa', 'TP-Link email', 'TP-Link password'),
      ('DoorBird', 'doorbird', 'DoorBird user', 'Password'),
      ('ESeeCloud', 'eseecloud', 'Username', 'Password'),
    ]) {
      final c = await form(tester, brand, id);
      expect(find.text(user), findsOneWidget, reason: brand);
      expect(find.text(password), findsOneWidget, reason: brand);
      expect(
        find.text(id == 'synology-surveillance' ? 'Server address' : 'Address'),
        findsOneWidget,
        reason: brand,
      );
      await c.close();
    }
  });
}
