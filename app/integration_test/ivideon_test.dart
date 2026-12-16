import 'package:camstead/core/hub/demo_ivideon.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_steps.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Ivideon (ADR 0101) through its cloud, in demo mode: Add camera → Other
/// camera → Ivideon → email and password → its cameras, and the camera
/// list. Demo data only: no Ivideon account, no real camera.
void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets("add Ivideon's cameras by signing in", (tester) async {
    await launchApp(tester);
    await enterDemo(tester);
    await pumpFor(tester, const Duration(seconds: 2));

    // ---- Ivideon: email and password, its cameras
    await tapOn(tester, find.byKey(const Key('cameras.add')));
    await waitFor(
      tester,
      find.byKey(const Key('add.address')),
      timeout: const Duration(seconds: 30),
    );
    await reveal(tester, find.byKey(const Key('add.other')));
    await tapOn(tester, find.byKey(const Key('add.other')));
    await waitFor(tester, find.byKey(const Key('add.brandSearch')));
    await tester.enterText(find.byKey(const Key('add.brandSearch')), 'ivideon');
    await waitFor(tester, find.byKey(Key(brandKey('Ivideon'))));
    await tapOn(tester, find.byKey(Key(brandKey('Ivideon'))));
    await readyUp(tester);
    await waitFor(tester, find.byKey(const Key('add.signInEmail')));
    await tester.enterText(
      find.byKey(const Key('add.signInEmail')),
      DemoIvideon.email,
    );
    await tester.enterText(
      find.byKey(const Key('add.signInPassword')),
      'Fake-ivideon-pass-1',
    );
    FocusManager.instance.primaryFocus?.unfocus();
    await pumpFor(tester, const Duration(milliseconds: 500));
    await shot(tester, '01_ivideon_sign_in');
    await tapOn(tester, find.byKey(const Key('add.signInSubmit')));
    await waitFor(tester, find.byKey(const Key('add.channelsSubmit')));
    await shot(tester, '02_ivideon_cameras');
    result("Ivideon's sign-in: the account's cameras, no code");
    await tapOn(tester, find.byKey(const Key('add.channelsSubmit')));
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 30),
    );
    await pumpFor(tester, const Duration(seconds: 1));
    await shot(tester, '03_ivideon_added');
    await tapOn(tester, find.byKey(const Key('add.done')));
    await pumpFor(tester, const Duration(seconds: 2));
    await reveal(tester, find.byKey(const Key('camera.${DemoIvideon.shopId}')));
    await pumpFor(tester, const Duration(seconds: 1));
    await shot(tester, '04_cameras');
    result('the camera list has both Ivideon cameras');
  });
}
