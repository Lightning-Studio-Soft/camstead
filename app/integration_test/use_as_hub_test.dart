import 'dart:async';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_keep_alive.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';
import 'package:path_provider/path_provider.dart';

import 'support.dart';

/// "Use as hub" (ADR 0018), Android: an old phone kept at home becomes the
/// hub. "Phone only" with a test-pattern camera (`RTSP_URL`), then Settings
/// → Hub → Use as hub, with the helper at `RENDEZVOUS_URL`. The host
/// (docs/qa/2026-10-11-use-as-hub/use_as_hub_qa.sh) then checks it from
/// outside the phone: another phone pairs on its home-network address and
/// reaches it through the helper, with the app in the background, and
/// after a reboot.
///
/// The phone stays the hub afterwards, for the host's reboot check.
const _rtsp = String.fromEnvironment('RTSP_URL');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('an old phone becomes the hub of the home', (tester) async {
    expect(_rtsp, isNotEmpty, reason: 'RTSP_URL');
    await launchApp(tester, env: Env.fromDefines());
    // A clean start. Relaunching registers new instances: read them after.
    if (GetIt.I<PhoneHub>().hubId != null || GetIt.I<HubSessions>().hasHub) {
      await GetIt.I<HubSessions>().forgetAll();
      await GetIt.I<PhoneHub>().erase();
      await launchApp(tester, env: Env.fromDefines());
    }
    final phone = GetIt.I<PhoneHub>();
    final sessions = GetIt.I<HubSessions>();
    expect(phone.canBeHome, isTrue);

    // This phone only, with one camera.
    await waitFor(tester, find.byKey(const Key('welcome.start')));
    await tester.tap(find.byKey(const Key('welcome.start')));
    await waitFor(tester, find.byKey(const Key('add.address')));
    await tester.ensureVisible(find.byKey(const Key('add.other')));
    await tester.tap(find.byKey(const Key('add.other')));
    // Other camera lists brands first (ADR 0052); a link is one tap more.
    await waitFor(tester, find.byKey(const Key('add.paste')));
    await tapOn(tester, find.byKey(const Key('add.paste')));
    await waitFor(tester, find.byKey(const Key('add.rtspMain')));
    await tester.enterText(find.byKey(const Key('add.rtspMain')), _rtsp);
    await tester.enterText(find.byKey(const Key('add.rtspName')), 'Garden');
    await tester.ensureVisible(find.byKey(const Key('add.rtspSubmit')));
    await tester.tap(find.byKey(const Key('add.rtspSubmit')));
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 60),
    );
    await tester.tap(find.byKey(const Key('add.done')));
    await pumpFor(tester, const Duration(seconds: 2));

    // Settings → Hub → Use as hub.
    unawaited(GetIt.I<GoRouter>().push(SettingsPaths.hub));
    await waitFor(tester, find.byKey(const Key('hub.useAsHub')));
    await pumpFor(tester, const Duration(seconds: 1));
    await shot(tester, 'hub_01_phone_only');
    await tester.tap(find.byKey(const Key('hub.useAsHub')));
    await waitFor(tester, find.byKey(const Key('hub.confirmUseAsHub')));
    await shot(tester, 'hub_02_confirm');
    final started = DateTime.now();
    await tester.tap(find.byKey(const Key('hub.confirmUseAsHub')));
    // A fresh hub: the owner chooses how other phones reach it away from
    // home, then comes back.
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
    await shot(tester, 'hub_03_away');
    await tester.tap(find.byKey(const Key('away.camstead')));
    await pumpFor(tester, const Duration(milliseconds: 500));
    await tester.tap(find.byKey(const Key('away.save')));
    // It shows the hub connecting to the helper, then back to the hub.
    await pumpFor(tester, const Duration(seconds: 3));
    await shot(tester, 'hub_04_away_saved');
    GetIt.I<GoRouter>().pop();
    await waitFor(tester, find.byKey(const Key('hub.battery')));
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'hub_05_on');

    final info = await phone.start();
    expect(info.home, isTrue);
    expect(info.lan, isNotEmpty);
    expect(phone.home, isTrue);
    final status = await GetIt.I<HubKeepAlive>().status();
    expect(status.running, isTrue, reason: 'the service holds the hub');
    result('at home on ${info.lan.join(', ')}; service running');

    // Another phone's invitation, for the host's probe (in the app's own
    // folder, never a log).
    final invite = await sessions.require.createInvite(
      const InviteRequest(role: HubRole.admin),
    );
    expect(invite.isOk, isTrue, reason: '${invite.failureOrNull}');
    final link = invite.valueOrNull!.uri;
    expect(link, contains('a=${info.lan.first}'));
    final file = File(
      '${(await getApplicationSupportDirectory()).path}/qa_invite',
    );
    await file.writeAsString(link);

    // The host checks the hub from outside, puts the app in the background
    // and brings it back.
    var paused = false;
    var resumed = false;
    final observer = _Lifecycle((s) {
      if (s == AppLifecycleState.paused) paused = true;
      if (paused && s == AppLifecycleState.resumed) resumed = true;
    });
    WidgetsBinding.instance.addObserver(observer);
    addTearDown(() => WidgetsBinding.instance.removeObserver(observer));
    result('HUB_QA_READY');
    final wait = Stopwatch()..start();
    while (!resumed) {
      expect(wait.elapsed, lessThan(const Duration(minutes: 4)));
      await Future<void>.delayed(const Duration(milliseconds: 500));
    }
    if (file.existsSync()) await file.delete();
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'hub_06_back');
    result('back in the app; the hub stays on');
  });
}

class _Lifecycle with WidgetsBindingObserver {
  _Lifecycle(this.onChange);
  final void Function(AppLifecycleState) onChange;
  @override
  void didChangeAppLifecycleState(AppLifecycleState state) => onChange(state);
}

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');
