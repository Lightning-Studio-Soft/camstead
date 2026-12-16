import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// First run, no camera: "Phone only" starts the hub inside the app and
/// opens Add camera; Back before a camera is added undoes that setup and
/// shows Welcome again, not the cameras. No camera, no hub, no account.
/// `tool/capture_shots.sh <device> <out> integration_test/phone_only_first_run_test.dart`
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('Phone only, then Back: Welcome again, nothing kept', (
    tester,
  ) async {
    await launchApp(tester);
    if (GetIt.I<PhoneHub>().hubId != null || GetIt.I<HubSessions>().hasHub) {
      await GetIt.I<HubSessions>().forgetAll();
      await GetIt.I<PhoneHub>().erase();
      await launchApp(tester);
    }
    final phone = GetIt.I<PhoneHub>();
    final sessions = GetIt.I<HubSessions>();
    await waitFor(tester, find.byKey(const Key('welcome.start')));
    await shot(tester, 'first_01_welcome');

    await tester.tap(find.byKey(const Key('welcome.start')));
    await waitFor(tester, find.byKey(const Key('add.address')));
    expect(phone.hubId, isNotNull);
    expect(sessions.activeHub?.id, phone.hubId);
    result('Phone only started its hub ${phone.hubId} and opened Add camera');
    await shot(tester, 'first_02_add_camera');

    await tester.pageBack();
    await waitFor(tester, find.byKey(const Key('welcome.title')));
    await waitUntil(tester, 'the hub inside the app erased', () {
      return phone.hubId == null && !sessions.hasHub;
    });
    expect(find.byKey(const Key('cameras.list')), findsNothing);
    result('Back from Add camera: Welcome, no hub kept');
    await shot(tester, 'first_03_welcome_again');

    // Phone only again works from there.
    await tester.tap(find.byKey(const Key('welcome.start')));
    await waitFor(tester, find.byKey(const Key('add.address')));
    expect(sessions.activeHub?.id, phone.hubId);
    result('Phone only again: Add camera');
    await tester.pageBack();
    await waitFor(tester, find.byKey(const Key('welcome.title')));
    await waitUntil(tester, 'erased again', () => phone.hubId == null);
  });
}

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');
