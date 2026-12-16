import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';

import '../helpers/fake_video.dart';
import '../helpers/test_app.dart';

void main() {
  tearDown(resetTestApp);

  testWidgets('demo journey: welcome → cameras → live → history → appearance', (
    tester,
  ) async {
    final video = FakeVideoPlatform.install();
    await pumpTestApp(tester);
    // Tall enough for all four cameras under the Home and Away cards.
    tester.view.physicalSize = const Size(1170, 2760);
    expect(find.byKey(const Key('welcome.title')), findsOneWidget);

    await tester.tap(find.byKey(const Key('welcome.demo')));
    await settle(tester);
    expect(GetIt.I<HubSessions>().isDemo, isTrue);
    for (final id in [
      DemoHub.livingId,
      DemoHub.doorId,
      DemoHub.yardId,
      DemoHub.garageId,
    ]) {
      expect(find.byKey(Key('camera.$id')), findsOneWidget);
    }
    expect(find.text('Living Room'), findsOneWidget);

    // Home → Away: each card says what alerts then.
    expect(find.text('Front Door only'), findsOneWidget);
    expect(find.text('3 cameras'), findsOneWidget);
    await tester.tap(find.byKey(const Key('mode.away')));
    await settle(tester);

    // Live view (demo engine: first frame at once).
    await tester.tap(find.byKey(const Key('camera.${DemoHub.livingId}')));
    await settle(tester);
    // The joystick is behind Controls, with what the camera does.
    expect(find.byKey(const Key('live.tile.controls')), findsOneWidget);
    expect(find.byKey(const Key('live.tile.detection')), findsOneWidget);
    expect(find.text('Live · Standard'), findsOneWidget);
    expect(find.byKey(const Key('live.siren')), findsOneWidget);
    await tester.tap(find.byKey(const Key('live.back')));
    await settle(tester);
    expect(find.byKey(const Key('cameras.mode')), findsOneWidget);

    // History tab: clips by day, a filter, then a clip saved for good.
    await tester.tap(find.byKey(const Key('tab.history')));
    await settle(tester);
    expect(find.byKey(const Key('history.list')), findsOneWidget);
    expect(find.text('Today'), findsWidgets);
    await tester.tap(find.byKey(const Key('history.filter.pets')));
    await settle(tester);
    expect(find.text('Person'), findsNothing);
    await tester.tap(find.byKey(const Key('history.filter.all')));
    await settle(tester);
    final card = find.byWidgetPredicate(
      (w) =>
          w.key is ValueKey<String> &&
          (w.key! as ValueKey<String>).value.startsWith('clip.'),
    );
    await tester.tap(card.first);
    await settle(tester);
    expect(find.byKey(const Key('clip.scrubber')), findsOneWidget);
    expect(video.calls, contains('play'));
    await tester.tap(find.byKey(const Key('clip.save')));
    await settle(tester);
    expect(find.text('Saved. Kept forever'), findsOneWidget);
    await tester.pageBack();
    await settle(tester);
    await tester.tap(find.text('Saved').first);
    await settle(tester);
    expect(find.byKey(const Key('history.storage')), findsOneWidget);
    expect(card, findsOneWidget);

    // Settings → Appearance → a theme, applied app-wide.
    await tester.tap(find.byKey(const Key('tab.settings')));
    await settle(tester);
    await tester.tap(find.byKey(const Key('settings.appearance')));
    await settle(tester);
    await tester.tap(find.byKey(const Key('theme.lagoon_night')));
    await settle(tester);
    expect(GetIt.I<ThemeCubit>().state.active.id, 'lagoon_night');

    await closeTestApp(tester);
  });
}
