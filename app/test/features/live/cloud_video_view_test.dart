import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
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

Future<void> _frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

/// The live view of a Ring camera (ADR 0061): the sheet the first time,
/// Turn on starts the video, Not now leaves a calm state with the way to
/// the settings, and someone who can't turn it on gets no sheet and no
/// button.
void main() {
  late FakeHubRepository hub;
  late FakeLiveEngine engine;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
    engine = FakeLiveEngine();
  });
  tearDown(GetIt.I.reset);

  Widget screen({Camera? camera}) => themedApp(
    BlocProvider(
      create: (_) {
        final c = LiveCubit(
          hub: hub,
          engine: engine,
          sharer: RecordingSharer(),
          clock: testClock,
          cameraId: DemoHub.ringDoorId,
          camera: camera,
        );
        unawaited(c.start());
        return c;
      },
      child: CameraView(hub: hub),
    ),
  );

  testWidgets('the sheet asks; Turn on starts the video', (tester) async {
    hub = fakeHub()..addRingCamera();
    await tester.pumpWidget(screen());
    await _frames(tester);
    expect(find.text('Video through Ring'), findsOneWidget);
    expect(find.text("Live video goes through Ring's servers"), findsOneWidget);
    expect(engine.opened, isEmpty);
    await tester.tap(find.byKey(const Key('live.cloudVideoOn')));
    await _frames(tester);
    expect(hub.cloudVideoRequests, [(DemoHub.ringDoorId, true)]);
    expect(engine.opened, hasLength(1));
    expect(find.byKey(const Key('live.cloudVideoPanel')), findsNothing);
    await tester.pumpWidget(const SizedBox());
    await _frames(tester);
  });

  testWidgets('opened from the grid (the camera known): asked all the same', (
    tester,
  ) async {
    hub = fakeHub()..addRingCamera();
    final camera = (await hub.camera(DemoHub.ringDoorId)).valueOrNull!;
    await tester.pumpWidget(screen(camera: camera));
    await _frames(tester);
    expect(find.byKey(const Key('live.cloudVideoOn')), findsOneWidget);
    expect(engine.opened, isEmpty);
    await tester.pumpWidget(const SizedBox());
    await _frames(tester);
  });

  testWidgets('Not now: the calm state with Settings, no video', (
    tester,
  ) async {
    hub = fakeHub()..addRingCamera();
    await tester.pumpWidget(screen());
    await _frames(tester);
    await tester.tap(find.byKey(const Key('live.cloudVideoNotNow')));
    await _frames(tester);
    expect(hub.cloudVideoRequests, [(DemoHub.ringDoorId, false)]);
    expect(engine.opened, isEmpty);
    expect(find.byKey(const Key('live.cloudVideoPanel')), findsOneWidget);
    expect(find.text('Ring video is off'), findsWidgets);
    expect(find.text('Turn it on in settings'), findsOneWidget);
    expect(find.byKey(const Key('live.cloudVideoSettings')), findsOneWidget);
    expect(find.byKey(const Key('live.retry')), findsNothing);
    await tester.pumpWidget(const SizedBox());
    await _frames(tester);
  });

  testWidgets('a member: no sheet, no button', (tester) async {
    hub = fakeHub(role: HubRole.member)..addRingCamera();
    await tester.pumpWidget(screen());
    await _frames(tester);
    expect(find.byKey(const Key('live.cloudVideoOn')), findsNothing);
    expect(find.text('The owner can turn it on'), findsOneWidget);
    expect(find.byKey(const Key('live.cloudVideoSettings')), findsNothing);
    expect(engine.opened, isEmpty);
    await tester.pumpWidget(const SizedBox());
    await _frames(tester);
  });

  testWidgets('dismissed without an answer: still asked next time', (
    tester,
  ) async {
    hub = fakeHub()..addRingCamera();
    await tester.pumpWidget(screen());
    await _frames(tester);
    await tester.tapAt(const Offset(20, 20));
    await _frames(tester);
    expect(hub.cloudVideoRequests, isEmpty);
    final camera = (await hub.camera(DemoHub.ringDoorId)).valueOrNull!;
    expect(camera.cloudVideo, CloudVideo.ask);
    expect(engine.opened, isEmpty);
    await tester.pumpWidget(const SizedBox());
    await _frames(tester);
  });
}
