import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// "Move to a hub" (ADR 0018): set up Phone only with an RTSP camera, pair a
/// real hub, move the camera there, and watch it through the hub. The phone
/// hub is gone afterwards. `--dart-define=RTSP_URL=…` (reachable from the
/// phone and the hub) and `--dart-define=PAIR_URI=…` (a fresh hub).
const _rtsp = String.fromEnvironment('RTSP_URL');
const _pairUri = String.fromEnvironment('PAIR_URI');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('phone only, then a hub: the camera moves', (tester) async {
    expect(_rtsp, isNotEmpty, reason: 'RTSP_URL');
    expect(_pairUri, isNotEmpty, reason: 'PAIR_URI');
    await launchApp(tester);
    // A clean start. Relaunching registers new instances: read them after.
    if (GetIt.I<PhoneHub>().hubId != null || GetIt.I<HubSessions>().hasHub) {
      await GetIt.I<HubSessions>().forgetAll();
      await GetIt.I<PhoneHub>().erase();
      await launchApp(tester);
    }
    final phone = GetIt.I<PhoneHub>();
    final sessions = GetIt.I<HubSessions>();

    // Phone only, with one camera.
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
    final phoneHubId = phone.hubId;
    expect(phoneHubId, isNotNull);
    result('phone only set up with one camera');

    // Settings → Hub → Add a hub → paste the hub's link.
    GetIt.I<GoRouter>().go('/settings/hub');
    await waitFor(tester, find.byKey(const Key('hub.moveToHub')));
    await shot(tester, 'move_01_phone_hub_settings');
    await tester.ensureVisible(find.byKey(const Key('hub.moveToHub')));
    await tester.tap(find.byKey(const Key('hub.moveToHub')));
    // No hub at home yet: the guide first, then its Scan code (2026-12-05).
    await waitFor(tester, find.byKey(const Key('hubSetup.pair')));
    await tester.ensureVisible(find.byKey(const Key('hubSetup.pair')));
    await tester.tap(find.byKey(const Key('hubSetup.pair')));
    await waitFor(tester, find.byKey(const Key('pair.paste')));
    await tester.ensureVisible(find.byKey(const Key('pair.paste')));
    await tester.tap(find.byKey(const Key('pair.paste')));
    await waitFor(tester, find.byKey(const Key('pair.link')));
    await tester.enterText(find.byKey(const Key('pair.link')), _pairUri);
    await pumpFor(tester, const Duration(milliseconds: 500));
    // The keyboard can cover the button: bring it into view first.
    await tester.ensureVisible(find.byKey(const Key('pair.submit')));
    await pumpFor(tester, const Duration(milliseconds: 300));
    await tester.tap(find.byKey(const Key('pair.submit')).hitTestable());
    await waitFor(
      tester,
      find.byKey(const Key('pair.move')),
      timeout: const Duration(seconds: 30),
    );
    result('paired the hub; it offers to move 1 camera');
    await shot(tester, 'move_02_offer');

    final moving = DateTime.now();
    await tester.tap(find.byKey(const Key('pair.moveGo')));
    await waitFor(
      tester,
      find.text('1 camera moved'),
      timeout: const Duration(seconds: 60),
    );
    result('moved in ${DateTime.now().difference(moving).inMilliseconds} ms');
    await shot(tester, 'move_03_moved');
    expect(phone.hubId, isNull, reason: 'the phone hub is erased');
    expect(sessions.hubs.where((h) => h.id == phoneHubId), isEmpty);
    result('the phone hub is gone');

    // The camera plays through the hub now.
    await tester.tap(find.byKey(const Key('pair.open')));
    await finishAwaySetup(tester);
    GetIt.I<GoRouter>().go(AppRoutes.cameras);
    final tile = find.byWidgetPredicate(
      (w) =>
          w.key is ValueKey<String> &&
          (w.key! as ValueKey<String>).value.startsWith('camera.'),
    );
    await waitFor(tester, tile, timeout: const Duration(seconds: 20));
    await tester.tap(tile.first);
    await waitFor(
      tester,
      find.text('Live · Standard'),
      timeout: const Duration(seconds: 30),
    );
    result('live video through the hub');
    await pumpFor(tester, const Duration(seconds: 3));
    await shot(tester, 'move_04_live_on_hub');
  });
}

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');
