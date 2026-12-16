import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// "Phone only" opened again on the same data (ADR 0044): the hub inside
/// the app starts with the key the Keychain or Keystore kept, opens its
/// sealed camera passwords, and the camera is back with live video, with
/// no "Password needed". Run it after `phone_only_test.dart` on the same
/// device, both through `tool/capture_shots.sh` with `--no-uninstall` (a
/// fresh install would start from nothing). It sets nothing up and erases
/// nothing.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('Phone only, opened again: the same key, the camera back', (
    tester,
  ) async {
    await launchApp(tester);
    final phone = GetIt.I<PhoneHub>();
    final sessions = GetIt.I<HubSessions>();
    expect(phone.hubId, isNotNull, reason: 'run phone_only_test.dart first');
    expect(sessions.activeHub?.id, phone.hubId);

    // The app started its hub as it opened: it answers before anything
    // here starts it.
    final hub = sessions.require;
    expect(
      (await hub.cameras()).isOk,
      isTrue,
      reason: 'the hub inside the app answers',
    );
    final info = await phone.start();
    result('hub ${info.hubId} at ${info.address}, sealed ${info.sealed}');
    expect(info.sealed, isTrue);

    // The camera comes back on its own, with no password asked.
    final opened = DateTime.now();
    var cameras = const <Camera>[];
    final end = opened.add(const Duration(seconds: 60));
    while (DateTime.now().isBefore(end)) {
      cameras = (await hub.cameras()).valueOrNull ?? const [];
      if (cameras.length == 1 && cameras.single.isOnline) break;
      await pumpFor(tester, const Duration(seconds: 1));
    }
    expect(cameras, hasLength(1));
    final camera = cameras.single;
    result(
      'camera ${camera.brand} ${camera.status.wire} '
      '${DateTime.now().difference(opened).inMilliseconds} ms after the '
      'first read, needsPassword ${camera.needsPassword}',
    );
    expect(camera.isOnline, isTrue);
    expect(camera.wantsPassword, isFalse);

    final tile = find.byWidgetPredicate(
      (w) =>
          w.key is ValueKey<String> &&
          (w.key! as ValueKey<String>).value.startsWith('camera.'),
    );
    await waitFor(tester, tile, timeout: const Duration(seconds: 20));
    await pumpFor(tester, const Duration(seconds: 3));
    final asked = find.byKey(const Key('cameras.passwordsNeeded'));
    result('"Password needed" shown: ${asked.evaluate().isNotEmpty}');
    expect(asked, findsNothing);
    await shot(tester, 'reopen_01_cameras');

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
    await shot(tester, 'reopen_02_live');
  });
}

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');
