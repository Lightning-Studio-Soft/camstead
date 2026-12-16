import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// "Phone only" (ADR 0012, 0018), no hub: Welcome → Phone only (the hub
/// inside the app) → add a camera → live video. Either a Reolink camera
/// (`CAM_PASS`, the password of `CAM_USER`, default admin, never printed:
/// pass them with `--dart-define-from-file`; `CAM_HOST`, the camera address;
/// `--dart-define=CAM_FACTORY=true` for a reset camera's
/// factory login, an empty password) or any RTSP camera
/// (`--dart-define=RTSP_URL=rtsp://…`, e.g. a test pattern served by
/// mediamtx).
const _host = String.fromEnvironment('CAM_HOST');
const _password = String.fromEnvironment('CAM_PASS');
const _rtsp = String.fromEnvironment('RTSP_URL');
const _factory = bool.fromEnvironment('CAM_FACTORY');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('no hub: add a camera on this phone and watch it', (
    tester,
  ) async {
    expect(
      _password.isNotEmpty || _rtsp.isNotEmpty || _factory,
      isTrue,
      reason: 'CAM_PASS, CAM_FACTORY or RTSP_URL',
    );
    await launchApp(tester);
    // A clean start: forget what an earlier run set up. Relaunching
    // registers new instances: read them after.
    if (GetIt.I<PhoneHub>().hubId != null || GetIt.I<HubSessions>().hasHub) {
      await GetIt.I<HubSessions>().forgetAll();
      await GetIt.I<PhoneHub>().erase();
      await launchApp(tester);
    }
    final phone = GetIt.I<PhoneHub>();
    final sessions = GetIt.I<HubSessions>();
    await waitFor(tester, find.byKey(const Key('welcome.start')));
    await shot(tester, 'phone_01_welcome');

    final started = DateTime.now();
    await tester.tap(find.byKey(const Key('welcome.start')));
    await waitFor(tester, find.byKey(const Key('add.address')));
    result(
      'hub started on the phone and paired in '
      '${DateTime.now().difference(started).inMilliseconds} ms',
    );
    expect(sessions.activeHub?.id, phone.hubId);
    await shot(tester, 'phone_02_add_camera');

    final DateTime adding;
    if (_rtsp.isNotEmpty) {
      await tester.ensureVisible(find.byKey(const Key('add.other')));
      await tester.tap(find.byKey(const Key('add.other')));
      // Other camera lists brands first (ADR 0052); a link is one tap more.
      await waitFor(tester, find.byKey(const Key('add.paste')));
      await tapOn(tester, find.byKey(const Key('add.paste')));
      await waitFor(tester, find.byKey(const Key('add.rtspMain')));
      await tester.enterText(find.byKey(const Key('add.rtspMain')), _rtsp);
      await tester.enterText(find.byKey(const Key('add.rtspName')), 'Garden');
      await shot(tester, 'phone_03_rtsp');
      adding = DateTime.now();
      await tester.ensureVisible(find.byKey(const Key('add.rtspSubmit')));
      await tester.tap(find.byKey(const Key('add.rtspSubmit')));
    } else {
      expect(_host, isNotEmpty, reason: 'CAM_HOST: the camera address');
      await tester.enterText(find.byKey(const Key('add.address')), _host);
      adding = DateTime.now();
      await tester.tap(find.byKey(const Key('add.useAddress')));
      if (await addedOnFactoryLogin(tester)) {
        debugPrint(
          'CAMSTEAD_RESULT added on its factory login: no password asked',
        );
      } else {
        await submitCameraLogin(tester, password: _password);
      }
    }
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 60),
    );
    result(
      'camera added in ${DateTime.now().difference(adding).inMilliseconds} ms',
    );
    await shot(tester, 'phone_04_added');
    await tester.tap(find.byKey(const Key('add.done')));

    final tile = find.byWidgetPredicate(
      (w) =>
          w.key is ValueKey<String> &&
          (w.key! as ValueKey<String>).value.startsWith('camera.'),
    );
    await waitFor(tester, tile, timeout: const Duration(seconds: 20));
    await pumpFor(tester, const Duration(seconds: 3));
    await shot(tester, 'phone_05_cameras');
    final live = DateTime.now();
    await tester.tap(tile.first);
    await waitFor(
      tester,
      find.text('Live · Standard'),
      timeout: const Duration(seconds: 30),
    );
    result(
      'first frame in ${DateTime.now().difference(live).inMilliseconds} ms',
    );
    await pumpFor(tester, const Duration(seconds: 4));
    await shot(tester, 'phone_06_live');
  });
}

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');
