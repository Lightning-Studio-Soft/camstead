import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_steps.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Ring through its cloud (ADR 0061), in demo mode: Add camera → Other
/// camera → Ring → sign in → Ring's code → the account's cameras; then the
/// doorbell's first live view asks once ("Video through Ring"), Not now
/// leaves the calm state, its Settings button opens the camera's settings
/// with the switch, and turning it on brings the video back. Demo data
/// only: no Ring account, no real camera.
void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('add a Ring doorbell, then the first view asks once', (
    tester,
  ) async {
    await launchApp(tester);
    await enterDemo(tester);
    await pumpFor(tester, const Duration(seconds: 2));

    // ---- Add camera → Other camera → Ring
    await tapOn(tester, find.byKey(const Key('cameras.add')));
    // The scan's results come first; Other camera is further down.
    await waitFor(
      tester,
      find.byKey(const Key('add.address')),
      timeout: const Duration(seconds: 30),
    );
    await reveal(tester, find.byKey(const Key('add.other')));
    await tapOn(tester, find.byKey(const Key('add.other')));
    await waitFor(tester, find.byKey(const Key('add.brandSearch')));
    await tester.enterText(find.byKey(const Key('add.brandSearch')), 'ring');
    await waitFor(tester, find.byKey(Key(brandKey('Ring'))));
    await tapOn(tester, find.byKey(Key(brandKey('Ring'))));
    await readyUp(tester);
    await waitFor(tester, find.byKey(const Key('add.signInEmail')));
    await tester.enterText(
      find.byKey(const Key('add.signInEmail')),
      'you@example.com',
    );
    await tester.enterText(
      find.byKey(const Key('add.signInPassword')),
      'demo-password',
    );
    FocusManager.instance.primaryFocus?.unfocus();
    await shot(tester, 'app_01_sign_in');
    await tapOn(tester, find.byKey(const Key('add.signInSubmit')));

    await waitFor(tester, find.byKey(const Key('add.code')));
    await tester.enterText(find.byKey(const Key('add.code')), '424242');
    FocusManager.instance.primaryFocus?.unfocus();
    await shot(tester, 'app_02_code');
    result('sign-in answered maker_code_needed (sent to ***00): the code step');
    await tapOn(tester, find.byKey(const Key('add.codeSubmit')));

    await waitFor(tester, find.byKey(const Key('add.channelsSubmit')));
    await shot(tester, 'app_03_ring_cameras');
    result('the account listed its cameras (kind account)');
    await tapOn(tester, find.byKey(const Key('add.channelsSubmit')));
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 30),
    );
    await tapOn(tester, find.byKey(const Key('add.done')));

    // ---- the doorbell's first live view
    final tile = find.byKey(const Key('camera.${DemoHub.ringDoorId}'));
    await waitFor(tester, tile, timeout: const Duration(seconds: 30));
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'app_04_cameras');
    await tapOn(tester, tile);
    await waitFor(tester, find.byKey(const Key('live.cloudVideoOn')));
    await shot(tester, 'app_05_first_view_sheet');
    result('the first live view asked: Video through Ring');
    await tapOn(tester, find.byKey(const Key('live.cloudVideoNotNow')));
    await waitFor(tester, find.byKey(const Key('live.cloudVideoPanel')));
    await shot(tester, 'app_06_not_now');
    result('Not now: the calm state, no video');

    // ---- Settings → the switch
    await tapOn(tester, find.byKey(const Key('live.cloudVideoSettings')));
    final row = find.byKey(const Key('cameraSettings.cloudVideo'));
    await waitFor(tester, row);
    await shot(tester, 'app_07_settings_switch');
    await tapOn(tester, row);
    await pumpFor(tester, const Duration(seconds: 1));
    await shot(tester, 'app_08_settings_on');
    result('the settings switch turned it on');

    // ---- back to live: the video plays
    await tapOn(tester, find.byTooltip('Back'));
    await waitFor(
      tester,
      find.byKey(const Key('live.video')),
      timeout: const Duration(seconds: 30),
    );
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'app_09_live');
    result('back on live view: the video plays');
  });
}
