import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_tile.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// What a report on build 7 covered, on a device in Phone only (no hub) with
/// a real camera (`--dart-define=CAM_HOST=…`; `CAM_USER`, default admin, and
/// `CAM_PASS`, empty for a reset camera's factory login): App lock offered
/// after setup (once the cameras are in front), the live view's gear, a
/// long press and its actions, a
/// rename and a new group from the camera's settings page, the group's
/// section with Edit, Settings saying "this phone" with the hub-only rows
/// marked and explained, and with `CLOUD_URL` (signed out) Plans: the cloud
/// recording prices, each info sheet, and Set up opening cloud recording
/// (the camera uploads itself in Phone only, ADR 0034). The screens
/// show a real home: run it into a `private/` folder (rule 11).
const _host = String.fromEnvironment('CAM_HOST');
const _password = String.fromEnvironment('CAM_PASS');
const _cloud = String.fromEnvironment('CLOUD_URL');

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

/// A long press held for real time (on a device, `longPress` can lift
/// before the recognizer's timer fires).
Future<void> holdOn(WidgetTester tester, Finder finder) async {
  final gesture = await tester.startGesture(tester.getCenter(finder));
  await pumpFor(tester, const Duration(milliseconds: 900));
  await gesture.up();
  await pumpFor(tester, const Duration(milliseconds: 300));
}

/// Closes the sheet on screen (a tap on the scrim above it).
Future<void> closeSheet(WidgetTester tester) async {
  await tester.tapAt(const Offset(20, 120));
  await pumpFor(tester, const Duration(seconds: 1));
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('Phone only: lock offer, rename, groups, gear, hub-only rows', (
    tester,
  ) async {
    expect(_host, isNotEmpty, reason: 'CAM_HOST');
    await launchApp(
      tester,
      offerLock: true,
      env: const Env(
        name: 'e2e',
        devMenu: true,
        demoLiveEvents: false,
        cloudUrl: _cloud,
      ),
    );
    await waitFor(tester, find.byKey(const Key('welcome.start')));
    await tester.tap(find.byKey(const Key('welcome.start')));
    await waitFor(tester, find.byKey(const Key('add.address')));
    expect(
      GetIt.I<HubSessions>().activeHub?.id,
      GetIt.I<PhoneHub>().hubId,
      reason: 'the hub inside the app',
    );
    // Add camera opens over the cameras: the lock offer waits.
    expect(find.text('Lock Camstead?'), findsNothing);

    await tester.enterText(find.byKey(const Key('add.address')), _host);
    await tester.tap(find.byKey(const Key('add.useAddress')));
    if (!await addedOnFactoryLogin(tester)) {
      await submitCameraLogin(tester, password: _password);
    }
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 60),
    );
    await tester.tap(find.byKey(const Key('add.done')));

    // 1. Back on the cameras: App lock is offered, once.
    await waitFor(
      tester,
      find.text('Lock Camstead?'),
      timeout: const Duration(seconds: 20),
    );
    await shot(tester, 'org_01_lock_offer');
    await tester.tap(find.byKey(const Key('lockOffer.later')));
    await pumpFor(tester, const Duration(seconds: 1));
    result('App lock offered after setup, once the cameras were in front');

    // Every touch on the cameras list comes before any typing: in this
    // test, after text is entered in a sheet over the list, synthetic
    // touches on the list stop reaching its gestures (real touches do;
    // the README has that run, with repeated long presses).
    final tile = find.byType(CameraTile);
    await waitFor(tester, tile, timeout: const Duration(seconds: 20));

    // 2. Its live view's gear: the camera's settings page.
    await tester.tap(tile.first);
    await waitFor(
      tester,
      find.byKey(const Key('live.settings')),
      timeout: const Duration(seconds: 20),
    );
    await tester.tap(find.byKey(const Key('live.settings')));
    await waitFor(tester, find.byKey(const Key('cameraSettings.name')));
    await pumpFor(tester, const Duration(seconds: 1));
    await shot(tester, 'org_02_gear_settings');
    result('the live view has a gear; it opens the camera settings page');
    await tester.pageBack();
    await pumpFor(tester, const Duration(seconds: 1));
    await tester.pageBack();
    await waitFor(tester, tile);
    await pumpFor(tester, const Duration(seconds: 2));

    // 3. A long press: what can be done with it, then its settings.
    await holdOn(tester, tile.first);
    await waitFor(tester, find.byKey(const Key('cameraActions.rename')));
    expect(find.byKey(const Key('cameraActions.groups')), findsOneWidget);
    expect(find.byKey(const Key('cameraActions.remove')), findsOneWidget);
    await shot(tester, 'org_03_long_press');
    result('a long press offers settings, rename, groups and remove');
    await tester.tap(find.byKey(const Key('cameraActions.settings')));
    await waitFor(tester, find.byKey(const Key('cameraSettings.name')));

    // 4. Rename it there.
    await tester.tap(find.byKey(const Key('cameraSettings.name')));
    await waitFor(tester, find.byKey(const Key('camera.nameField')));
    await tester.enterText(
      find.byKey(const Key('camera.nameField')),
      'QA camera',
    );
    // Let the keyboard settle: it moves the sheet up.
    await pumpFor(tester, const Duration(seconds: 1));
    await tester.tap(find.byKey(const Key('camera.nameSave')));
    await waitUntil(
      tester,
      'the settings page to show the new name',
      () =>
          find.byKey(const Key('camera.nameField')).evaluate().isEmpty &&
          find
              .descendant(
                of: find.byKey(const Key('cameraSettings.name')),
                matching: find.text('QA camera'),
              )
              .evaluate()
              .isNotEmpty,
      timeout: const Duration(seconds: 30),
    );
    result('renamed from its settings page');

    // 5. A new group with it in it, there too.
    await tester.tap(find.byKey(const Key('cameraSettings.groups')));
    await waitFor(tester, find.byKey(const Key('groups.new')));
    expect(
      find.text('Cameras in a shared group are shared too'),
      findsNothing,
      reason: 'no sharing in Phone only',
    );
    await tester.tap(find.byKey(const Key('groups.new')));
    await waitFor(tester, find.byKey(const Key('groups.newName')));
    await tester.enterText(find.byKey(const Key('groups.newName')), 'Inside');
    await pumpFor(tester, const Duration(seconds: 1));
    await tester.tap(find.byKey(const Key('groups.newSave')));
    await waitFor(tester, find.text('Inside'));
    await pumpFor(tester, const Duration(seconds: 1));
    await shot(tester, 'org_04_groups');
    await tester.tap(find.byKey(const Key('groups.done')));
    await waitUntil(
      tester,
      'the settings page to show its group',
      () =>
          find.byKey(const Key('groups.done')).evaluate().isEmpty &&
          find
              .descendant(
                of: find.byKey(const Key('cameraSettings.groups')),
                matching: find.text('Inside'),
              )
              .evaluate()
              .isNotEmpty,
    );
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'org_05_camera_settings');
    result('grouped from its settings page, with no sharing hint');

    // 6. Back on the cameras: its new name, the group's section, Edit.
    await tester.pageBack();
    await waitUntil(
      tester,
      'the cameras to show the new name and the group',
      () =>
          find
              .descendant(of: tile, matching: find.text('QA camera'))
              .evaluate()
              .isNotEmpty &&
          find.byKey(const Key('cameras.section.Inside')).evaluate().isNotEmpty,
    );
    await pumpFor(tester, const Duration(seconds: 1));
    expect(find.text('Edit'), findsOneWidget, reason: 'its section has Edit');
    expect(find.byKey(const Key('cameras.newGroup')), findsOneWidget);
    await shot(tester, 'org_06_sections');
    result('back on the cameras: the new name, the group with Edit');

    // 7. Settings: "this phone", hub-only rows marked and explained.
    await tester.tap(find.text('Settings').last);
    await waitFor(tester, find.text('Phone only'));
    expect(find.text('This phone'), findsWidgets);
    expect(find.text('Needs a hub at home'), findsWidgets);
    await shot(tester, 'org_07_settings');
    await tester.tap(find.byKey(const Key('settings.homeAway')));
    await waitFor(tester, find.byKey(const Key('needsHub.why')));
    await shot(tester, 'org_08_needs_hub');
    result('Settings says this phone; Home & Away explains it needs a hub');

    // 8. With accounts on (`--dart-define=CLOUD_URL=…`, signed out):
    // Plans price cloud recording, explain each line, and Set up opens
    // cloud recording (sign in first).
    if (_cloud.isEmpty) return;
    await closeSheet(tester);
    await tester.tap(find.byKey(const Key('settings.plus')));
    await waitFor(tester, find.byKey(const Key('plans.list')));
    final plans = find
        .descendant(
          of: find.byKey(const Key('plans.list')),
          matching: find.byType(Scrollable),
        )
        .first;
    await tester.scrollUntilVisible(
      find.byKey(const Key('plans.info.backup')),
      200,
      scrollable: plans,
    );
    await tester.tap(find.byKey(const Key('plans.info.backup')));
    await waitFor(tester, find.text('Restore it any time'));
    await shot(tester, 'org_09_backup_info');
    await closeSheet(tester);
    await tester.scrollUntilVisible(
      find.byKey(const Key('plans.recording.setUp')),
      200,
      scrollable: plans,
    );
    await pumpFor(tester, const Duration(seconds: 1));
    final prices = [
      for (final k in ['events7', 'continuous7', 'hd30'])
        tester.widget<Text>(find.byKey(Key('plans.recording.$k'))).data,
    ];
    await shot(tester, 'org_10_recording_prices');
    result('Plans: cloud recording ${prices.join(', ')}');
    await tester.scrollUntilVisible(
      find.byKey(const Key('plans.recording.info')),
      -200,
      scrollable: plans,
    );
    await tester.tap(find.byKey(const Key('plans.recording.info')));
    await waitFor(tester, find.text('Separate from Plus'));
    await shot(tester, 'org_11_recording_info');
    await closeSheet(tester);
    await tester.scrollUntilVisible(
      find.byKey(const Key('plans.relay.info')),
      200,
      scrollable: plans,
    );
    await tester.tap(find.byKey(const Key('plans.relay.info')));
    await waitFor(tester, find.text('Direct when it can'));
    await shot(tester, 'org_12_relay_info');
    await closeSheet(tester);
    await tester.scrollUntilVisible(
      find.byKey(const Key('plans.recording.setUp')),
      -200,
      scrollable: plans,
    );
    // Phone only records in the cloud too (ADR 0034: the camera uploads
    // itself), so Set up opens Cloud recording, which asks to sign in.
    await tester.tap(find.byKey(const Key('plans.recording.setUp')));
    await waitFor(tester, find.byKey(const Key('cloudRecording.signIn')));
    await shot(tester, 'org_13_recording_sign_in');
    result(
      'Plans: backup, recording and relay explained; Set up opens cloud recording',
    );
  });
}
