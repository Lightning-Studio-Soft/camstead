import 'package:camstead/core/hub/demo_more_sources.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_steps.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// go2rtc's sources (ADR 0091 to 0094), in demo mode: Add camera → Other
/// camera → GoPro (its address, no login) added at once; Flussonic (its
/// server and login) → its streams; Roborock (the email, the camera's
/// pattern, the opt-in refused off, then on) → its code → its vacuums
/// (the one without a camera left out); a Creality K2 printer (no login);
/// then the GoPro's live view. Demo data only: no camera, server, account
/// or vacuum.
void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

String _id(int n) =>
    '0192a8f0-0000-7000-8000-${(DemoMoreSources.firstId + n).toRadixString(16).padLeft(12, '0')}';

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
}

Future<void> submit(WidgetTester tester) async {
  FocusManager.instance.primaryFocus?.unfocus();
  await pumpFor(tester, const Duration(milliseconds: 500));
  await reveal(tester, find.byKey(const Key('add.presetSubmit')));
  await tapOn(tester, find.byKey(const Key('add.presetSubmit')));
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

  testWidgets('a GoPro, a Flussonic server, a Roborock account and a '
      'Creality printer through Other camera', (tester) async {
    await launchApp(tester);
    await enterDemo(tester);
    await pumpFor(tester, const Duration(seconds: 2));

    // ---- a GoPro: its address, no login
    await toBrand(tester, 'gopro', 'GoPro');
    await waitFor(tester, find.byKey(const Key('add.presetSubmit')));
    expect(find.text('No login needed'), findsOneWidget);
    expect(find.byKey(const Key('add.presetPassword')), findsNothing);
    await tester.enterText(
      find.byKey(const Key('add.presetAddress')),
      '172.24.106.51:8080',
    );
    FocusManager.instance.primaryFocus?.unfocus();
    await pumpFor(tester, const Duration(milliseconds: 500));
    await shot(tester, '01_gopro_form');
    result("GoPro's form: its address, no login; plug it in by USB");
    await submit(tester);
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 30),
    );
    await shot(tester, '02_gopro_added');
    result('a GoPro HERO12 Black added');
    await done(tester);

    // ---- Flussonic: its server and login, its streams
    await toBrand(tester, 'fluss', 'Flussonic');
    await waitFor(tester, find.byKey(const Key('add.presetSubmit')));
    expect(find.text('Server address'), findsOneWidget);
    await tester.enterText(
      find.byKey(const Key('add.presetAddress')),
      '192.168.1.8',
    );
    await tester.enterText(
      find.byKey(const Key('add.presetUser')),
      'flussonic',
    );
    await tester.enterText(
      find.byKey(const Key('add.presetPassword')),
      'demo-flussonic',
    );
    FocusManager.instance.primaryFocus?.unfocus();
    await pumpFor(tester, const Duration(milliseconds: 500));
    await shot(tester, '03_flussonic_form');
    result("Flussonic's form: the server, the login in its config");
    await submit(tester);
    await waitFor(tester, find.byKey(const Key('add.channelsSubmit')));
    await shot(tester, '04_flussonic_streams');
    result(
      "Flussonic's streams as channels; the offline Back yard not offered",
    );
    await tapOn(tester, find.byKey(const Key('add.channelsSubmit')));
    await done(tester);

    // ---- Roborock: the email, the pattern, the opt-in; its code
    await toBrand(tester, 'robo', 'Roborock');
    await waitFor(tester, find.byKey(const Key('add.signInEmail')));
    expect(find.text('Camera pattern'), findsOneWidget);
    await tester.enterText(
      find.byKey(const Key('add.signInEmail')),
      'you@example.com',
    );
    await tester.enterText(find.byKey(const Key('add.signInPassword')), '1235');
    FocusManager.instance.primaryFocus?.unfocus();
    await pumpFor(tester, const Duration(milliseconds: 500));
    await reveal(tester, find.byKey(const Key('add.signInSubmit')));
    await tapOn(tester, find.byKey(const Key('add.signInSubmit')));
    await waitFor(tester, find.byKey(const Key('add.makerCloudOff')));
    await shot(tester, '05_roborock_opt_in_off');
    result("Roborock's sign-in: nothing sent while its opt-in is off");
    await tapOn(tester, find.byKey(const Key('add.makerCloud')));
    await reveal(tester, find.byKey(const Key('add.signInSubmit')));
    await tapOn(tester, find.byKey(const Key('add.signInSubmit')));
    await waitFor(tester, find.byKey(const Key('add.code')));
    await tester.enterText(find.byKey(const Key('add.code')), '246810');
    FocusManager.instance.primaryFocus?.unfocus();
    await pumpFor(tester, const Duration(milliseconds: 500));
    await shot(tester, '06_roborock_code');
    result("Roborock's emailed code asked for");
    await tapOn(tester, find.byKey(const Key('add.codeSubmit')));
    await waitFor(tester, find.byKey(const Key('add.channelsSubmit')));
    // The Q7+ has no camera: unticked (the hub would refuse it).
    await tapOn(tester, find.byKey(const Key('add.channel.1')));
    await shot(tester, '07_roborock_vacuums');
    result("the account's vacuums; the Q7+ (no camera) unticked");
    await tapOn(tester, find.byKey(const Key('add.channelsSubmit')));
    await done(tester);

    // ---- a Creality K2 printer: its address, no login
    await toBrand(tester, 'creal', 'Creality');
    await waitFor(tester, find.byKey(const Key('add.presetSubmit')));
    await tester.enterText(
      find.byKey(const Key('add.presetAddress')),
      '192.168.1.60',
    );
    await shot(tester, '08_creality_form');
    await submit(tester);
    await done(tester);
    result('a Creality K2 printer added with no login');

    // ---- the cameras, then the GoPro's live view
    await scrollToTop(tester);
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, '09_cameras');
    final gopro = find.byKey(Key('camera.${_id(0)}'));
    await reveal(tester, gopro);
    await tapOn(tester, gopro);
    await waitFor(
      tester,
      find.byKey(const Key('live.video')),
      timeout: const Duration(seconds: 30),
    );
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, '10_gopro_live');
    result("the GoPro's live view plays");
    await tapOn(tester, find.byKey(const Key('live.back')));
  });
}
