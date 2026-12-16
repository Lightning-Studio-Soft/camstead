import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// On a device: demo mode end to end (make e2e-android).
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('demo: welcome → cameras → live → history → settings', (
    tester,
  ) async {
    await launchApp(tester);
    final sessions = GetIt.I<HubSessions>();
    if (sessions.hasHub) {
      if (sessions.isDemo) await sessions.leaveDemo();
      GetIt.I<GoRouter>().go(AppRoutes.welcome);
      await pumpFor(tester, const Duration(seconds: 1));
    }
    await tapOn(tester, find.byKey(const Key('welcome.demo')));
    await waitFor(tester, find.byKey(const Key('camera.${DemoHub.livingId}')));

    await tester.tap(find.byKey(const Key('mode.away')));
    await pumpFor(tester, const Duration(seconds: 1));
    await tester.tap(find.byKey(const Key('mode.home')));
    await pumpFor(tester, const Duration(seconds: 1));

    await tester.tap(find.byKey(const Key('camera.${DemoHub.livingId}')));
    await waitFor(tester, find.text('Live · Standard'));
    await tester.tap(find.byKey(const Key('live.hd')));
    await waitFor(tester, find.text('Live · HD'));
    await tester.tap(find.byKey(const Key('live.fullscreen')));
    await pumpFor(tester, const Duration(seconds: 2));
    expect(find.byKey(const Key('live.joystick')), findsNothing);
    await tester.tap(find.byKey(const Key('live.fullscreen')));
    await pumpFor(tester, const Duration(seconds: 2));
    // A phone held upright turns back to portrait after fullscreen; the iOS
    // Simulator's own orientation stays landscape, so hold it upright.
    await SystemChrome.setPreferredOrientations([DeviceOrientation.portraitUp]);
    addTearDown(() => SystemChrome.setPreferredOrientations(const []));
    await pumpFor(tester, const Duration(seconds: 1));
    await waitFor(tester, find.byKey(const Key('live.tile.controls')));
    await openControls(tester);
    await waitFor(tester, find.byKey(const Key('live.joystick')));
    await tester.tap(find.byKey(const Key('live.back')));
    await pumpFor(tester, const Duration(seconds: 1));

    await tester.tap(find.byKey(const Key('tab.history')));
    await waitFor(tester, find.byKey(const Key('history.list')));
    // A demo clip downloads (progress), then plays (bundled asset).
    final card = find.byWidgetPredicate(
      (w) =>
          w.key is ValueKey<String> &&
          (w.key! as ValueKey<String>).value.startsWith('clip.0'),
    );
    await waitFor(tester, card);
    await tester.tap(card.first);
    await waitFor(tester, find.byKey(const Key('clip.scrubber')));
    await pumpFor(tester, const Duration(seconds: 3));
    await tester.tap(find.byKey(const Key('clip.save')));
    await waitFor(tester, find.text('Saved. Kept forever'));
    await tester.pageBack();
    await pumpFor(tester, const Duration(seconds: 1));
    await tester.tap(find.text('Saved').first);
    await waitFor(tester, find.byKey(const Key('history.storage')));
    await tester.tap(find.byKey(const Key('tab.settings')));
    await waitFor(tester, find.byKey(const Key('settings.appearance')));
  });
}
