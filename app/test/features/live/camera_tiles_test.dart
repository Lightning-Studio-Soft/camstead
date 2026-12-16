import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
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

/// The camera page like Tapo's (2026-12-04): big tiles under
/// the video, the joystick behind Controls, pinch and double-tap, and a
/// small "… is live" the first time.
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

  Widget screen(String id, {FakeHubRepository? on}) {
    final h = on ?? hub;
    return themedApp(
      BlocProvider(
        create: (_) => startedLive(
          LiveCubit(
            hub: h,
            engine: engine,
            sharer: RecordingSharer(),
            clock: testClock,
            cameraId: id,
            camera: DemoHub.cameras(testNow).firstWhere((c) => c.id == id),
          ),
        ),
        child: CameraView(hub: h),
      ),
    );
  }

  Future<void> close(WidgetTester tester) async {
    await tester.pumpWidget(const SizedBox());
    await frames(tester, 60);
  }

  void phone(WidgetTester tester) {
    tester.view.physicalSize = const Size(390, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
  }

  testWidgets("an owner's tiles say what the camera does", (tester) async {
    phone(tester);
    await tester.pumpWidget(screen(DemoHub.livingId));
    await frames(tester, 20);
    final detection = find.byKey(const Key('live.tile.detection'));
    final recording = find.byKey(const Key('live.tile.recording'));
    expect(detection, findsOneWidget);
    expect(recording, findsOneWidget);
    // The demo's living room records all day; its siren isn't automatic.
    expect(
      find.descendant(of: recording, matching: find.text('24/7')),
      findsOneWidget,
    );
    expect(
      find.descendant(
        of: find.byKey(const Key('live.tile.siren')),
        matching: find.text('Off'),
      ),
      findsOneWidget,
    );
    // Detection opens its pages.
    await tester.tap(detection);
    await frames(tester);
    expect(find.byKey(const Key('live.detection.sound')), findsOneWidget);
    expect(find.byKey(const Key('live.detection.ai')), findsOneWidget);
    await close(tester);
  });

  testWidgets('on a phone the joystick is behind Controls', (tester) async {
    phone(tester);
    await tester.pumpWidget(screen(DemoHub.livingId));
    await frames(tester, 20);
    expect(find.byKey(const Key('live.joystick')), findsNothing);
    final controls = find.byKey(const Key('live.tile.controls'));
    await tester.ensureVisible(controls);
    await tester.tap(controls);
    await frames(tester);
    expect(find.byKey(const Key('live.joystick')), findsOneWidget);
    await tester.tap(controls);
    await frames(tester);
    expect(find.byKey(const Key('live.joystick')), findsNothing);
    await close(tester);
  });

  testWidgets('a viewer gets no settings tiles', (tester) async {
    phone(tester);
    final viewer = fakeHub(role: HubRole.viewer);
    await tester.pumpWidget(screen(DemoHub.livingId, on: viewer));
    await frames(tester, 20);
    expect(find.byKey(const Key('live.tile.detection')), findsNothing);
    expect(find.byKey(const Key('live.tile.recording')), findsNothing);
    await close(tester);
  });

  testWidgets('a double tap on the video opens full screen', (tester) async {
    phone(tester);
    await tester.pumpWidget(screen(DemoHub.livingId));
    await frames(tester, 20);
    final zoom = find.byKey(const Key('live.zoom'));
    await tester.tap(zoom);
    await tester.pump(const Duration(milliseconds: 50));
    await tester.tap(zoom);
    await frames(tester, 5);
    expect(find.byIcon(CsIconsBold.cornersIn), findsOneWidget);
    // And back.
    await tester.tap(zoom);
    await tester.pump(const Duration(milliseconds: 50));
    await tester.tap(zoom);
    await frames(tester, 5);
    expect(find.byIcon(CsIconsBold.cornersOut), findsOneWidget);
    await close(tester);
  });

  testWidgets('pinching zooms the picture in', (tester) async {
    phone(tester);
    await tester.pumpWidget(screen(DemoHub.livingId));
    await frames(tester, 20);
    final zoom = find.byKey(const Key('live.zoom'));
    final center = tester.getCenter(zoom);
    final a = await tester.startGesture(center - const Offset(20, 0));
    final b = await tester.startGesture(center + const Offset(20, 0));
    await tester.pump();
    for (var i = 1; i <= 10; i++) {
      await a.moveTo(center - Offset(20.0 + i * 8, 0));
      await b.moveTo(center + Offset(20.0 + i * 8, 0));
      await tester.pump();
    }
    await a.up();
    await b.up();
    await frames(tester, 3);
    final viewer = tester.widget<InteractiveViewer>(
      find.descendant(of: zoom, matching: find.byType(InteractiveViewer)),
    );
    expect(
      viewer.transformationController!.value.getMaxScaleOnAxis(),
      greaterThan(1.5),
    );
    // Zoomed in, one finger looks around.
    expect(viewer.panEnabled, isTrue);
    await close(tester);
  });

  testWidgets('a new camera\'s first picture says "… is live", once', (
    tester,
  ) async {
    phone(tester);
    // Only a camera just added says it.
    await tester.pumpWidget(screen(DemoHub.doorId));
    await frames(tester);
    engine.opened.single.play();
    await frames(tester, 5);
    expect(find.textContaining('is live'), findsNothing);
    await close(tester);

    await GetIt.I<LocalPrefs>().setBool(
      LocalPrefs.liveNew(hub.hubId, DemoHub.livingId),
      value: true,
    );
    engine = FakeLiveEngine();
    await tester.pumpWidget(screen(DemoHub.livingId));
    await frames(tester);
    engine.opened.single.play();
    await frames(tester, 5);
    expect(find.text('Living Room is live'), findsOneWidget);
    await close(tester);

    engine = FakeLiveEngine();
    await tester.pumpWidget(screen(DemoHub.livingId));
    await frames(tester);
    engine.opened.single.play();
    await frames(tester, 5);
    expect(find.text('Living Room is live'), findsNothing);
    await close(tester);
  });
}

LiveCubit startedLive(LiveCubit c) {
  unawaited(c.start());
  return c;
}
