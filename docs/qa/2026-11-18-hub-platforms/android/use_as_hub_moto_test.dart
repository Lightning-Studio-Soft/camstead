// "Use as hub" on a real Android phone (a Moto G Play) with a Reolink
// E1 Pro: README here. Its home is docs/qa/2026-11-18-hub-platforms/android/;
// moto_qa.sh copies it into app/integration_test/ for the run only (flutter
// test runs integration tests from there) and removes the copy afterwards.
//
// QA_PHASE=setup (default): Phone only, the camera added through Add camera
// with the `test` login (`--dart-define-from-file=~/.config/camstead/cam.env`)
// or, with `RTSP_URL` (and `RTSP_SUB_URL`), a test-pattern camera added by
// its link (Other camera → paste, as use_as_hub_test), then live view on the phone with its frames counted, then Settings → Hub → Use
// as hub (away access: home network only), and an admin invite for the host's
// second client. It prints HUB_QA_READY and waits for the app to go to the
// background and come back.
//
// QA_PHASE=cleanup: Use as hub off, then the camera removed through the
// camera's Remove, so nothing keeps streaming from the phone.
import 'dart:async';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_keep_alive.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_tile.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';
import 'package:path_provider/path_provider.dart';

import 'real_camera_support.dart';
import 'support.dart';

const _phase = String.fromEnvironment('QA_PHASE', defaultValue: 'setup');
const _rtsp = String.fromEnvironment('RTSP_URL');
const _rtspSub = String.fromEnvironment('RTSP_SUB_URL');

/// Phone only with a test-pattern RTSP camera, added by its link.
Future<String> _phoneOnlyWithPattern(WidgetTester tester) async {
  await launchApp(tester);
  if (GetIt.I<PhoneHub>().hubId != null || GetIt.I<HubSessions>().hasHub) {
    await GetIt.I<HubSessions>().forgetAll();
    await GetIt.I<PhoneHub>().erase();
    await launchApp(tester);
  }
  await waitFor(tester, find.byKey(const Key('welcome.phoneOnly')));
  await tester.tap(find.byKey(const Key('welcome.phoneOnly')));
  await waitFor(tester, find.byKey(const Key('add.address')));
  await tester.ensureVisible(find.byKey(const Key('add.other')));
  await tester.tap(find.byKey(const Key('add.other')));
  await waitFor(tester, find.byKey(const Key('add.paste')));
  await tapOn(tester, find.byKey(const Key('add.paste')));
  await waitFor(tester, find.byKey(const Key('add.rtspMain')));
  await tester.enterText(find.byKey(const Key('add.rtspMain')), _rtsp);
  if (_rtspSub.isNotEmpty) {
    await tester.enterText(find.byKey(const Key('add.rtspSub')), _rtspSub);
  }
  await tester.enterText(find.byKey(const Key('add.rtspName')), 'Pattern');
  await tester.ensureVisible(find.byKey(const Key('add.rtspSubmit')));
  await tester.tap(find.byKey(const Key('add.rtspSubmit')));
  await waitFor(
    tester,
    find.byKey(const Key('add.done')),
    timeout: const Duration(seconds: 60),
  );
  await tester.tap(find.byKey(const Key('add.done')));
  await waitFor(
    tester,
    find.byType(CameraTile),
    timeout: const Duration(seconds: 20),
  );
  await pumpFor(tester, const Duration(seconds: 2));
  final cameras = (await hub.cameras()).valueOrNull ?? const [];
  expect(cameras, hasLength(1));
  return cameras.single.id;
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  if (_phase == 'cleanup') {
    testWidgets('use as hub off, the camera removed', (tester) async {
      await launchApp(tester);
      final phone = GetIt.I<PhoneHub>();
      await waitFor(
        tester,
        find.byType(CameraTile),
        timeout: const Duration(seconds: 40),
      );
      await pumpFor(tester, const Duration(seconds: 2));
      if (phone.home) {
        unawaited(GetIt.I<GoRouter>().push(SettingsPaths.hub));
        await waitFor(tester, find.byKey(const Key('hub.useAsHub')));
        await pumpFor(tester, const Duration(seconds: 1));
        await tapOn(tester, find.byKey(const Key('hub.useAsHub')));
        await tester.tap(find.byKey(const Key('hub.confirmUseAsHub')));
        await waitUntil(
          tester,
          'the hub restarted as this phone only',
          () =>
              !phone.home &&
              find.byKey(const Key('hub.battery')).evaluate().isEmpty,
          timeout: const Duration(seconds: 30),
        );
        await pumpFor(tester, const Duration(seconds: 2));
        await shot(tester, 'cleanup_01_off');
        GetIt.I<GoRouter>().pop();
        await pumpFor(tester, const Duration(seconds: 2));
      }
      final status = await GetIt.I<HubKeepAlive>().status();
      result(
        'use as hub off: home=${phone.home}, service running=${status.running}',
      );

      await waitFor(tester, find.byType(CameraTile));
      await holdOn(tester, find.byType(CameraTile).first);
      await tapOn(tester, find.byKey(const Key('cameraActions.remove')));
      await waitFor(tester, find.byKey(const Key('camera.confirmRemove')));
      await tester.tap(find.byKey(const Key('camera.confirmRemove')));
      await waitUntil(
        tester,
        'the camera removed',
        () => find.byType(CameraTile).evaluate().isEmpty,
        timeout: const Duration(seconds: 30),
      );
      await pumpFor(tester, const Duration(seconds: 2));
      final left = (await hub.cameras()).valueOrNull;
      result('cameras left on the phone hub: ${left?.length}');
      await shot(tester, 'cleanup_02_no_camera');
    });
    return;
  }

  testWidgets(
    'the Moto becomes the hub of the home with the real camera',
    timeout: const Timeout(Duration(minutes: 40)),
    (tester) async {
      // Phone only with the real camera, through Add camera (one factory
      // admin try first: agent-notes/owners-camera.md "Traps").
      final cameraId = _rtsp.isEmpty
          ? await phoneOnlyWithCamera(tester)
          : await _phoneOnlyWithPattern(tester);
      result(
        _rtsp.isEmpty
            ? 'camera $cameraId added with the CAM_USER login'
            : 'test-pattern camera $cameraId added by its link',
      );
      await shot(tester, 'phone_01_cameras');

      // Live view on the phone, frames counted from the decoder.
      await tester.tap(find.byType(CameraTile).first);
      final liveStart = DateTime.now();
      await waitFor(
        tester,
        find.text('Live · Standard'),
        timeout: const Duration(seconds: 40),
      );
      result(
        'phone live view: first frame in '
        '${DateTime.now().difference(liveStart).inMilliseconds} ms',
      );
      LiveCubit cubit() =>
          tester.element(find.byType(CameraView)).read<LiveCubit>();
      await pumpFor(tester, const Duration(seconds: 2));
      final a = await cubit().state.view?.stats();
      await pumpFor(tester, const Duration(seconds: 10));
      final b = await cubit().state.view?.stats();
      if (a != null && b != null) {
        result(
          'phone live view: ${b.framesDecoded - a.framesDecoded} frames '
          'decoded in 10 s, ${b.width}x${b.height}, '
          'dropped ${b.framesDropped - a.framesDropped}',
        );
      } else {
        result('phone live view: no stats');
      }
      await shot(tester, 'phone_02_live');
      await tester.pageBack();
      await pumpFor(tester, const Duration(seconds: 2));

      // Settings → Hub → Use as hub; away access: home network only.
      final phone = GetIt.I<PhoneHub>();
      expect(phone.canBeHome, isTrue);
      unawaited(GetIt.I<GoRouter>().push(SettingsPaths.hub));
      await waitFor(tester, find.byKey(const Key('hub.useAsHub')));
      await pumpFor(tester, const Duration(seconds: 1));
      await shot(tester, 'hub_01_phone_only');
      await tester.tap(find.byKey(const Key('hub.useAsHub')));
      await waitFor(tester, find.byKey(const Key('hub.confirmUseAsHub')));
      await shot(tester, 'hub_02_confirm');
      final started = DateTime.now();
      await tester.tap(find.byKey(const Key('hub.confirmUseAsHub')));
      await waitFor(
        tester,
        find.byKey(const Key('away.save')),
        timeout: const Duration(seconds: 30),
      );
      result(
        'use as hub: restarted at home in '
        '${DateTime.now().difference(started).inMilliseconds} ms',
      );
      await pumpFor(tester, const Duration(seconds: 1));
      await tester.tap(find.byKey(const Key('away.off')));
      await pumpFor(tester, const Duration(milliseconds: 500));
      await tester.tap(find.byKey(const Key('away.save')));
      await pumpFor(tester, const Duration(seconds: 3));
      GetIt.I<GoRouter>().pop();
      await waitFor(tester, find.byKey(const Key('hub.battery')));
      await pumpFor(tester, const Duration(seconds: 2));
      await shot(tester, 'hub_03_on');

      final info = await phone.start();
      expect(info.home, isTrue);
      expect(info.lan, isNotEmpty);
      final status = await GetIt.I<HubKeepAlive>().status();
      expect(status.running, isTrue, reason: 'the service holds the hub');
      // The addresses go only to the private log (LAN addresses).
      result('at home on ${info.lan.length} address(es); service running');

      // An admin invite for the host's second client, in the app's own
      // folder (never a log).
      final invite = await GetIt.I<HubSessions>().require.createInvite(
        const InviteRequest(role: HubRole.admin),
      );
      expect(invite.isOk, isTrue, reason: '${invite.failureOrNull}');
      final file = File(
        '${(await getApplicationSupportDirectory()).path}/qa_invite',
      );
      await file.writeAsString(invite.valueOrNull!.uri);

      // The host checks the hub from outside, sends the app to the
      // background and back, then writes `qa_done` (run-as). Lifecycle
      // events weren't seen reliably here under flutter test on the Moto.
      final done = File(
        '${(await getApplicationSupportDirectory()).path}/qa_done',
      );
      if (done.existsSync()) await done.delete();
      result('HUB_QA_READY');
      final wait = Stopwatch()..start();
      while (!done.existsSync()) {
        expect(wait.elapsed, lessThan(const Duration(minutes: 30)));
        await Future<void>.delayed(const Duration(milliseconds: 500));
      }
      await done.delete();
      if (file.existsSync()) await file.delete();
      await pumpFor(tester, const Duration(seconds: 3));
      await shot(tester, 'hub_04_back');
      result('back in the app; the hub stays on (home=${phone.home})');
    },
  );
}
