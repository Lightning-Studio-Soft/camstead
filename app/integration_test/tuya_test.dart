import 'package:camstead/core/hub/demo_tuya.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_steps.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Tuya through its cloud (ADR 0067), in demo mode: Add camera → Other
/// camera → Tuya → its lines (Cameras with ONVIF, Cameras through Tuya's
/// cloud) → the project's form (the Smart Life link and ONVIF lines, where
/// the secret is kept) → a secret Tuya refuses → the right one → the
/// linked account's camera and doorbell → both added; then the doorbell's
/// first live view asks once ("Video through Tuya", with the line about
/// the project's video service), Turn on plays it; the camera's first view
/// asks too, Not now leaves the calm state. Demo data only: no Tuya
/// project or account, no real camera.
void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('add Tuya cameras through its cloud, then their first views '
      'ask once', (tester) async {
    await launchApp(tester);
    await enterDemo(tester);
    await pumpFor(tester, const Duration(seconds: 2));

    // ---- Tuya: its lines, then the cloud project's form
    await tapOn(tester, find.byKey(const Key('cameras.add')));
    await waitFor(
      tester,
      find.byKey(const Key('add.address')),
      timeout: const Duration(seconds: 30),
    );
    await reveal(tester, find.byKey(const Key('add.other')));
    await tapOn(tester, find.byKey(const Key('add.other')));
    await waitFor(tester, find.byKey(const Key('add.brandSearch')));
    await tester.enterText(find.byKey(const Key('add.brandSearch')), 'tuya');
    await waitFor(tester, find.byKey(Key(brandKey('Tuya'))));
    await tapOn(tester, find.byKey(Key(brandKey('Tuya'))));
    await readyUp(tester);
    await waitFor(tester, find.byKey(const Key('add.line.tuya-cloud')));
    expect(find.byKey(const Key('add.line.tuya')), findsOneWidget);
    FocusManager.instance.primaryFocus?.unfocus();
    await pumpFor(tester, const Duration(milliseconds: 500));
    await shot(tester, 'app_01_tuya_lines');
    result("Tuya's lines: Cameras with ONVIF and Cameras through Tuya's cloud");

    await tapOn(tester, find.byKey(const Key('add.line.tuya-cloud')));
    await waitFor(tester, find.byKey(const Key('add.tuyaTitle')));
    expect(find.text('Your Tuya project'), findsOneWidget);
    expect(
      find.text("Link Smart Life to it in Tuya's console"),
      findsOneWidget,
    );
    expect(
      find.text("Works without Tuya's cloud through ONVIF"),
      findsOneWidget,
    );
    await tester.enterText(
      find.byKey(const Key('add.tuyaAccessId')),
      DemoTuya.accessId,
    );
    await tester.enterText(
      find.byKey(const Key('add.tuyaSecret')),
      DemoTuya.wrongSecret,
    );
    FocusManager.instance.primaryFocus?.unfocus();
    await pumpFor(tester, const Duration(milliseconds: 500));
    await shot(tester, 'app_02_tuya_project');
    result(
      "the project's form: Access ID, Access Secret, the Smart Life "
      'link and ONVIF lines',
    );
    await tapOn(tester, find.byKey(const Key('add.tuyaSubmit')));
    await waitFor(
      tester,
      find.text('Access ID or Secret is wrong'),
      timeout: const Duration(seconds: 30),
    );
    await shot(tester, 'app_03_tuya_refused');
    result('a secret Tuya refuses: said under the field');

    // The form comes back empty after a refusal (nothing typed is kept).
    await tester.enterText(
      find.byKey(const Key('add.tuyaAccessId')),
      DemoTuya.accessId,
    );
    await tester.enterText(
      find.byKey(const Key('add.tuyaSecret')),
      'demo-tuya-secret-0000000000000001',
    );
    FocusManager.instance.primaryFocus?.unfocus();
    await tapOn(tester, find.byKey(const Key('add.tuyaSubmit')));
    await waitFor(
      tester,
      find.byKey(const Key('add.channelsSubmit')),
      timeout: const Duration(seconds: 30),
    );
    expect(find.textContaining('Smart Camera'), findsOneWidget);
    expect(find.textContaining('Video Doorbell'), findsOneWidget);
    await shot(tester, 'app_04_tuya_cameras');
    result("the linked account's camera and doorbell to choose, no code");
    await tapOn(tester, find.byKey(const Key('add.channelsSubmit')));
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 30),
    );
    await tapOn(tester, find.byKey(const Key('add.done')));

    // ---- the cameras, then the doorbell's first live view asks once
    final door = find.byKey(const Key('camera.${DemoTuya.doorId}'));
    await pumpFor(tester, const Duration(seconds: 2));
    await reveal(tester, door);
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'app_05_cameras');
    result('both added to the cameras');
    await tapOn(tester, door);
    await waitFor(tester, find.byKey(const Key('live.cloudVideoNote')));
    expect(find.text('Video through Tuya'), findsOneWidget);
    expect(find.text("Uses your Tuya project's video service"), findsOneWidget);
    await shot(tester, 'app_06_tuya_first_view');
    result('the first live view asked: Video through Tuya, with its line');
    await tapOn(tester, find.byKey(const Key('live.cloudVideoOn')));
    await waitFor(
      tester,
      find.byKey(const Key('live.video')),
      timeout: const Duration(seconds: 30),
    );
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'app_07_tuya_live');
    result('Turn on: the video plays');
    await tapOn(tester, find.byTooltip('Back'));

    // ---- the camera's first view: Not now
    final camera = find.byKey(const Key('camera.${DemoTuya.cameraId}'));
    await pumpFor(tester, const Duration(seconds: 1));
    await scrollToTop(tester);
    await reveal(tester, camera);
    await tapOn(tester, camera);
    await waitFor(tester, find.byKey(const Key('live.cloudVideoOn')));
    expect(find.text('Video through Tuya'), findsOneWidget);
    await shot(tester, 'app_08_tuya_first_view_camera');
    await tapOn(tester, find.byKey(const Key('live.cloudVideoNotNow')));
    await waitFor(tester, find.byKey(const Key('live.cloudVideoPanel')));
    await shot(tester, 'app_09_tuya_not_now');
    result('Not now: the calm state, no video');
  });
}
