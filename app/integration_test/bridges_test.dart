import 'package:camstead/core/hub/demo_bridges.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_steps.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Bridges (ADR 0074 to 0078) and the LAN protocols (ADR 0079 to 0081), in
/// demo mode: Add camera → Other camera → Home Assistant (its server and
/// a token, a refused one first) → its cameras; Frigate (its server and
/// user) → its cameras; a TP-Link Kasa camera (the TP-Link login) and a
/// DoorBird (its user), each added at once; an ESeeCloud recorder (admin
/// by default) → two of its inputs; then the DoorBird's live view. Demo
/// data only: no server, camera or recorder.
void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

String _id(int n) =>
    '0192a8f0-0000-7000-8000-${(DemoBridges.firstId + n).toRadixString(16).padLeft(12, '0')}';

Future<void> toBrand(WidgetTester tester, String search, String brand) async {
  await scrollToTop(tester);
  await tapOn(tester, find.byKey(const Key('cameras.add')));
  await waitFor(
    tester,
    find.byKey(const Key('add.address')),
    timeout: const Duration(seconds: 30),
  );
  await reveal(tester, find.byKey(const Key('add.other')));
  await tapOn(tester, find.byKey(const Key('add.other')));
  await waitFor(tester, find.byKey(const Key('add.brandSearch')));
  await tester.enterText(find.byKey(const Key('add.brandSearch')), search);
  await waitFor(tester, find.byKey(Key(brandKey(brand))));
  await tapOn(tester, find.byKey(Key(brandKey(brand))));
  await readyUp(tester);
  await waitFor(tester, find.byKey(const Key('add.presetSubmit')));
}

Future<void> fill(
  WidgetTester tester, {
  required String address,
  required String password,
  String? user,
}) async {
  await tester.enterText(find.byKey(const Key('add.presetAddress')), address);
  if (user != null) {
    await tester.enterText(find.byKey(const Key('add.presetUser')), user);
  }
  await tester.enterText(find.byKey(const Key('add.presetPassword')), password);
  FocusManager.instance.primaryFocus?.unfocus();
  await pumpFor(tester, const Duration(milliseconds: 500));
}

Future<void> submit(WidgetTester tester) async {
  await reveal(tester, find.byKey(const Key('add.presetSubmit')));
  await tapOn(tester, find.byKey(const Key('add.presetSubmit')));
}

Future<void> addChosen(WidgetTester tester) async {
  await tapOn(tester, find.byKey(const Key('add.channelsSubmit')));
  await done(tester);
}

Future<void> done(WidgetTester tester) async {
  await waitFor(
    tester,
    find.byKey(const Key('add.done')),
    timeout: const Duration(seconds: 30),
  );
  await tapOn(tester, find.byKey(const Key('add.done')));
  await pumpFor(tester, const Duration(seconds: 1));
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('servers, a Kasa camera, a DoorBird and an ESeeCloud recorder '
      'through Other camera', (tester) async {
    await launchApp(tester);
    await enterDemo(tester);
    await pumpFor(tester, const Duration(seconds: 2));

    // ---- Home Assistant: its server and a token, a refused one first
    await toBrand(tester, 'home', 'Home Assistant');
    expect(find.text('Server address'), findsOneWidget);
    expect(find.text('Access token'), findsOneWidget);
    await fill(tester, address: 'homeassistant.local:8123', password: 'wrong');
    await submit(tester);
    await waitFor(tester, find.text('Token refused'));
    await shot(tester, '01_home_assistant_token_refused');
    result("Home Assistant's form: its server and a token; a wrong one said");
    await fill(
      tester,
      address: 'homeassistant.local:8123',
      password: 'demo-long-lived-token',
    );
    await submit(tester);
    await waitFor(tester, find.byKey(const Key('add.channelsSubmit')));
    await shot(tester, '02_home_assistant_cameras');
    result("Home Assistant's cameras as channels: Front door, Garden");
    await addChosen(tester);

    // ---- Frigate: its server and a user
    await toBrand(tester, 'frigate', 'Frigate');
    await fill(
      tester,
      address: '192.168.1.9:8971',
      user: 'viewer',
      password: 'demo-frigate',
    );
    await shot(tester, '03_frigate_form');
    result("Frigate's form: the server, a Frigate user");
    await submit(tester);
    await waitFor(tester, find.byKey(const Key('add.channelsSubmit')));
    await shot(tester, '04_frigate_cameras');
    await addChosen(tester);
    result("Frigate's two cameras added");

    // ---- a TP-Link Kasa camera: the TP-Link login, added at once
    await toBrand(tester, 'kasa', 'TP-Link Kasa');
    expect(find.text('TP-Link email'), findsOneWidget);
    await fill(
      tester,
      address: '192.168.1.80',
      user: 'you@example.com',
      password: 'demo-tp-link',
    );
    await shot(tester, '05_kasa_form');
    await submit(tester);
    await waitFor(tester, find.byKey(const Key('add.done')));
    await shot(tester, '06_kasa_added');
    result('a Kasa camera added with the TP-Link login');
    await done(tester);

    // ---- a DoorBird: its user, added at once
    await toBrand(tester, 'doorbird', 'DoorBird');
    expect(find.text('DoorBird user'), findsOneWidget);
    await fill(
      tester,
      address: '192.168.1.81',
      user: 'abcdef0001',
      password: 'demo-doorbird',
    );
    await shot(tester, '07_doorbird_form');
    result("DoorBird's form: the setup line, its user");
    await submit(tester);
    await done(tester);

    // ---- an ESeeCloud recorder: admin by default, two of its inputs
    await toBrand(tester, 'esee', 'ESeeCloud');
    await fill(tester, address: '192.168.1.70', password: 'demo-dvr');
    await shot(tester, '08_eseecloud_form');
    await submit(tester);
    await waitFor(tester, find.byKey(const Key('add.channelsSubmit')));
    for (final n in [0, 2]) {
      await tapOn(tester, find.byKey(Key('add.channel.$n')));
    }
    await shot(tester, '09_eseecloud_inputs');
    result("the recorder's four inputs; two chosen");
    await addChosen(tester);

    // ---- the cameras, then the DoorBird's live view
    await scrollToTop(tester);
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, '10_cameras');
    final door = find.byKey(Key('camera.${_id(5)}'));
    await reveal(tester, door);
    await tapOn(tester, door);
    await waitFor(
      tester,
      find.byKey(const Key('live.video')),
      timeout: const Duration(seconds: 30),
    );
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, '11_doorbird_live');
    result("the DoorBird's live view plays");
    await tapOn(tester, find.byKey(const Key('live.back')));
  });
}
