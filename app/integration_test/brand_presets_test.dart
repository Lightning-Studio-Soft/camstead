import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_steps.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Brand presets in Phone only (ADR 0052): two brands added through Other
/// camera, from the brand list, against test patterns that mediamtx serves
/// at the brands' own paths with a login
/// (docs/qa/2026-10-18-brand-presets/presets_qa.sh camera start): a
/// Hikvision camera (`/Streaming/Channels/101`, `102`), then channel 2 of
/// a Dahua recorder (`/cam/realmonitor?channel=2&subtype=0`, `1`) after
/// one wrong password. Then live view on each. Test patterns only, never
/// the test camera.
const _host = String.fromEnvironment(
  'CAM_HOST',
  defaultValue: '10.0.2.2:18990',
);
const _user = String.fromEnvironment('CAM_USER', defaultValue: 'qa-brand');
const _pass = String.fromEnvironment('CAM_PASS', defaultValue: 'Pattern-1');

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

/// Closes the keyboard, then taps Add: with the keyboard up, the end of a
/// recorder's longer form can sit under it.
Future<void> _submit(WidgetTester tester) async {
  FocusManager.instance.primaryFocus?.unfocus();
  await pumpFor(tester, const Duration(seconds: 1));
  await tapOn(tester, find.byKey(const Key('add.presetSubmit')));
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('two brands through the brand list, then live view', (
    tester,
  ) async {
    await launchApp(tester);
    // A clean start: forget what an earlier run set up.
    if (GetIt.I<PhoneHub>().hubId != null || GetIt.I<HubSessions>().hasHub) {
      await GetIt.I<HubSessions>().forgetAll();
      await GetIt.I<PhoneHub>().erase();
      await launchApp(tester);
    }
    await tapOn(tester, find.byKey(const Key('welcome.start')));
    await waitFor(
      tester,
      find.byKey(const Key('add.address')),
      timeout: const Duration(seconds: 60),
    );
    await shot(tester, '01_add_camera');

    // ---- a Hikvision camera, found by search
    await tapOn(tester, find.byKey(const Key('add.other')));
    final hikvision = find.byKey(Key(brandKey('Hikvision')));
    await waitFor(tester, find.byKey(const Key('add.paste')));
    await waitFor(tester, find.byKey(Key(brandKey('Reolink'))));
    await shot(tester, '02_brands');
    await tester.enterText(find.byKey(const Key('add.brandSearch')), 'hik');
    await waitFor(tester, hikvision);
    await shot(tester, '03_brand_search');
    await tapOn(tester, hikvision);
    await readyUp(tester);
    await waitFor(tester, find.byKey(const Key('add.line.hikvision')));
    await shot(tester, '04_brand_lines');
    await tapOn(tester, find.byKey(const Key('add.line.hikvision')));
    await waitFor(tester, find.byKey(const Key('add.presetAddress')));
    await tester.enterText(find.byKey(const Key('add.presetAddress')), _host);
    await tester.enterText(find.byKey(const Key('add.presetUser')), _user);
    await tester.enterText(find.byKey(const Key('add.presetPassword')), _pass);
    await tester.enterText(find.byKey(const Key('add.presetName')), 'Gate');
    await shot(tester, '05_hikvision_form');
    await _submit(tester);
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 60),
    );
    await shot(tester, '06_hikvision_added');
    result('Hikvision camera added at $_host');
    await tapOn(tester, find.byKey(const Key('add.done')));

    // ---- channel 2 of a Dahua recorder, a wrong password first
    await waitFor(tester, find.byKey(const Key('cameras.add')));
    await pumpFor(tester, const Duration(seconds: 1));
    await tapOn(tester, find.byKey(const Key('cameras.add')));
    await waitFor(
      tester,
      find.byKey(const Key('add.other')),
      timeout: const Duration(seconds: 30),
    );
    await tapOn(tester, find.byKey(const Key('add.other')));
    await waitFor(tester, find.byKey(const Key('add.brandSearch')));
    await tester.enterText(find.byKey(const Key('add.brandSearch')), 'dahua');
    await waitFor(tester, find.byKey(Key(brandKey('Dahua'))));
    await tapOn(tester, find.byKey(Key(brandKey('Dahua'))));
    await readyUp(tester);
    await waitFor(tester, find.byKey(const Key('add.line.dahua-nvr')));
    await tapOn(tester, find.byKey(const Key('add.line.dahua-nvr')));
    await waitFor(tester, find.byKey(const Key('add.presetChannel')));
    await tester.enterText(find.byKey(const Key('add.presetAddress')), _host);
    await tester.enterText(find.byKey(const Key('add.presetChannel')), '2');
    await tester.enterText(find.byKey(const Key('add.presetUser')), _user);
    await tester.enterText(
      find.byKey(const Key('add.presetPassword')),
      'not-it',
    );
    await _submit(tester);
    await waitFor(
      tester,
      find.text('Wrong camera password'),
      timeout: const Duration(seconds: 60),
    );
    await shot(tester, '07_dahua_wrong_password');
    result('Dahua recorder: a wrong password, said once');
    await tester.enterText(find.byKey(const Key('add.presetPassword')), _pass);
    await tester.enterText(find.byKey(const Key('add.presetName')), 'Yard');
    await shot(tester, '08_dahua_form');
    await _submit(tester);
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 60),
    );
    await shot(tester, '09_dahua_added');
    result('Dahua recorder channel 2 added');
    await tapOn(tester, find.byKey(const Key('add.done')));

    // ---- both in the grid, then live view on each
    final tile = find.byWidgetPredicate(
      (w) =>
          w.key is ValueKey<String> &&
          (w.key! as ValueKey<String>).value.startsWith('camera.'),
    );
    await waitFor(tester, tile, timeout: const Duration(seconds: 30));
    await pumpFor(tester, const Duration(seconds: 3));
    await shot(tester, '10_cameras');
    for (final (i, name) in ['Gate', 'Yard'].indexed) {
      await tapOn(tester, find.text(name).first);
      await waitFor(
        tester,
        find.byWidgetPredicate(
          (w) =>
              (w is Text && (w.data?.startsWith('Live · ') ?? false)) ||
              w.key == const Key('live.failureText'),
        ),
        timeout: const Duration(seconds: 40),
      );
      final live = find.byWidgetPredicate(
        (w) => w is Text && (w.data?.startsWith('Live · ') ?? false),
      );
      expect(live, findsWidgets, reason: '$name plays');
      await pumpFor(tester, const Duration(seconds: 3));
      await shot(tester, '${11 + i}_live_${name.toLowerCase()}');
      result('$name: live');
      await scrollToTop(tester);
      await tapOn(tester, find.byKey(const Key('live.back')));
      await waitFor(tester, tile);
      await pumpFor(tester, const Duration(seconds: 1));
    }
  });
}
