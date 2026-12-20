import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_live.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

Future<void> frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

/// The spinner over the video while the page waits for it (2026-12-20).
void main() {
  late FakeHubRepository hub;
  late FakeLiveEngine engine;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
    hub = fakeHub();
    engine = FakeLiveEngine();
  });
  tearDown(GetIt.I.reset);

  final spinner = find.byKey(const Key('live.spinner'));
  final words = find.byKey(const Key('live.connectingText'));

  Widget door({bool ring = false}) => themedApp(
    BlocProvider(
      create: (_) {
        final c = LiveCubit(
          hub: hub,
          engine: engine,
          sharer: RecordingSharer(),
          clock: testClock,
          cameraId: DemoHub.doorId,
          camera: DemoHub.cameras(testNow)
              .firstWhere((c) => c.id == DemoHub.doorId),
        );
        if (ring) c.ring();
        return startedLive(c);
      },
      child: CameraView(hub: hub),
    ),
  );

  Future<void> close(WidgetTester tester) async {
    await tester.pumpWidget(const SizedBox());
    await frames(tester);
  }

  testWidgets('a spinner and the words, once, until the first frame', (
    tester,
  ) async {
    await tester.pumpWidget(door());
    await frames(tester);
    expect(spinner, findsOneWidget);
    // Said under the spinner, not again in the title bar.
    expect(find.text('Connecting'), findsOneWidget);
    expect(
      find.descendant(
        of: find.byKey(const Key('live.connecting')),
        matching: find.text('Connecting'),
      ),
      findsOneWidget,
    );
    // Centred over the video.
    final stage = tester.getRect(find.byKey(const Key('live.connecting')));
    expect(tester.getCenter(spinner).dx, closeTo(stage.center.dx, 1));
    engine.opened.single.play();
    await frames(tester);
    expect(spinner, findsNothing);
    expect(find.text('Live · Standard'), findsOneWidget);
    await close(tester);
  });

  testWidgets('it comes again when the video is opened again', (tester) async {
    await tester.pumpWidget(door());
    await frames(tester);
    engine.opened.single.fail(const AppFailure(FailureKind.offline));
    await frames(tester);
    expect(spinner, findsNothing);
    await tester.tap(find.byKey(const Key('live.retry')).first);
    await frames(tester, 3);
    expect(spinner, findsOneWidget);
    await close(tester);
  });

  testWidgets('never over a failure, and the title bar says the failure', (
    tester,
  ) async {
    await tester.pumpWidget(door());
    await frames(tester);
    engine.opened.single.fail(const AppFailure(FailureKind.offline));
    await frames(tester);
    expect(spinner, findsNothing);
    expect(find.byKey(const Key('live.failureText')), findsOneWidget);
    await close(tester);
  });

  testWidgets('never over the privacy panel', (tester) async {
    await tester.pumpWidget(door());
    await frames(tester);
    hub.push(
      CameraUpdated(
        DemoHub.cameras(testNow)
            .firstWhere((c) => c.id == DemoHub.doorId)
            .copyWith(status: CameraStatus.privacy),
      ),
    );
    await frames(tester);
    expect(find.byKey(const Key('live.privacyPanel')), findsOneWidget);
    expect(spinner, findsNothing);
    await close(tester);
  });

  testWidgets('the words are the spinner\'s label for a screen reader', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    await tester.pumpWidget(door());
    await frames(tester);
    expect(find.bySemanticsLabel('Connecting'), findsOneWidget);
    handle.dispose();
    await close(tester);
  });

  group('a ring tapped while it connects', () {
    // Talk and Dismiss cover the bottom of the screen: the spinner and its
    // words stay above them, in the page and in full screen, at any text.
    for (final (name, size, scale, full) in [
      ('page', const Size(390, 844), 1.0, false),
      ('page at 2x text', const Size(390, 844), 2.0, false),
      ('full screen, a phone on its side', const Size(844, 390), 1.0, true),
      ('full screen at 2x text', const Size(844, 390), 2.0, true),
      ('full screen, upright', const Size(390, 844), 1.0, true),
    ]) {
      testWidgets(name, (tester) async {
        tester.view
          ..physicalSize = const Size(390, 844)
          ..devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        addTearDown(tester.platformDispatcher.clearAllTestValues);
        await tester.pumpWidget(door(ring: true));
        await frames(tester);
        if (full) {
          await tester.tap(
            find.byKey(const Key('live.fullscreen')).hitTestable(),
          );
          await frames(tester);
        }
        // Then turned and scaled, as a person's phone may be.
        tester.view.physicalSize = size;
        tester.platformDispatcher.textScaleFactorTestValue = scale;
        await frames(tester);
        final bar = tester.getRect(find.byKey(const Key('live.ringBar')));
        final group = tester
            .getRect(spinner)
            .expandToInclude(tester.getRect(words));
        expect(spinner, findsOneWidget);
        expect(
          group.bottom,
          lessThanOrEqualTo(bar.top + 0.5),
          reason: 'the bar is at ${bar.top}, the words end at ${group.bottom}',
        );
        await close(tester);
      });
    }
  });
}

LiveCubit startedLive(LiveCubit c) {
  unawaited(c.start());
  return c;
}
