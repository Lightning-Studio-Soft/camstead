import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_settings_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/camera_settings_screen.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fake_live.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// A Wyze camera at home over TUTK (ADR 0082): its video comes from home
/// first, so the first view neither asks nor waits for video through
/// Wyze's cloud; the switch in its settings is only Wyze's cloud when it
/// can't be reached at home.
void main() {
  late FakeHubRepository hub;
  late FakeLiveEngine engine;

  setUp(() {
    hub = fakeHub()..addWyzeHomeCamera();
    engine = FakeLiveEngine();
  });

  LiveCubit cubit() => LiveCubit(
    hub: hub,
    engine: engine,
    sharer: RecordingSharer(),
    clock: testClock,
    cameraId: DemoHub.wyzeHomeId,
  );

  test('at home, video is never "off", whatever the cloud answer', () async {
    final c = Camera.fromJson(
      (await hub.camera(DemoHub.wyzeHomeId)).valueOrNull!.toJson(),
    );
    expect(c.capabilities.localVideo, isTrue);
    for (final answer in CloudVideo.values) {
      expect(c.copyWith(cloudVideo: answer).cloudVideoOff, isFalse);
    }
    // A camera whose video is only the cloud's still waits.
    final ring = c.copyWith(
      capabilities: DemoHub.ringDoorbell,
      cloudVideo: CloudVideo.ask,
    );
    expect(ring.cloudVideoOff, isTrue);
  });

  blocTest<LiveCubit, LiveState>(
    'the first view plays without asking',
    build: cubit,
    act: (c) async {
      await c.start();
      await pumpEventQueue();
    },
    verify: (c) {
      expect(engine.opened, isNotEmpty, reason: 'video from home');
      expect(c.state.cloudVideoOff, isFalse);
      expect(c.state.failure?.code, isNot(LiveCubit.cloudVideoOffCode));
      expect(c.state.effect, isNull, reason: 'nothing asked');
    },
  );

  testWidgets("the switch says it's only for when it can't be reached at "
      'home', (tester) async {
    final cubit = CameraSettingsCubit(hub, DemoHub.wyzeHomeId);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(value: cubit, child: const CameraSettingsView()),
      ),
    );
    await tester.pumpAndSettle();
    final row = find.byKey(const Key('cameraSettings.cloudVideo'));
    expect(row, findsOneWidget);
    expect(find.text('Video through Wyze'), findsOneWidget);
    expect(find.text("When it doesn't answer at home"), findsOneWidget);
    expect(find.text("Live video goes through Wyze's servers"), findsNothing);
    // Below the camera's picture at the top of the page.
    await tester.ensureVisible(row);
    await tester.pumpAndSettle();
    await tester.tap(row);
    await tester.pumpAndSettle();
    expect(hub.cloudVideoRequests, [(DemoHub.wyzeHomeId, true)]);
    await cubit.close();
  });
}
