import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fake_live.dart';
import '../../helpers/fakes.dart';

/// A hub that refuses to switch video through the maker's cloud.
class _SwitchFails extends FakeHubRepository {
  _SwitchFails() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<Camera>> setCloudVideo(String id, {required bool on}) async =>
      const Err(AppFailure(FailureKind.offline));
}

/// Video through Ring's cloud (ADR 0061): off until the owner says so, the
/// first view asks once, "Not now" is remembered, and no live session is
/// asked for before it's on.
void main() {
  late FakeHubRepository hub;
  late FakeLiveEngine engine;

  setUp(() {
    hub = fakeHub()..addRingCamera();
    engine = FakeLiveEngine();
  });

  LiveCubit cubit() => LiveCubit(
    hub: hub,
    engine: engine,
    sharer: RecordingSharer(),
    clock: testClock,
    cameraId: DemoHub.ringDoorId,
  );

  blocTest<LiveCubit, LiveState>(
    'the first view asks once and opens no video',
    build: cubit,
    act: (c) async {
      await c.start();
      await pumpEventQueue();
    },
    verify: (c) {
      expect(engine.opened, isEmpty, reason: 'no Ring video before it is on');
      expect(c.state.cloudVideoOff, isTrue);
      expect(c.state.phase, LivePhase.failed);
      expect(c.state.failure?.code, LiveCubit.cloudVideoOffCode);
      expect(c.state.effect, isNull, reason: 'the ask was a one-shot');
      expect(c.state.effectId, 1, reason: 'asked exactly once');
    },
  );

  test(
    'the sheet is asked once per view, even when the camera updates',
    () async {
      final effects = <LiveEffect?>[];
      final c = cubit();
      final sub = c.stream.listen((s) => effects.add(s.effect));
      await c.start();
      await pumpEventQueue();
      // An update about the same camera (an event's activity, say).
      await c.retry();
      await pumpEventQueue();
      expect(effects.where((e) => e == LiveEffect.askCloudVideo), hasLength(1));
      expect(engine.opened, isEmpty);
      await sub.cancel();
      await c.close();
    },
  );

  test('Turn on: the hub hears it, then live video starts', () async {
    final c = cubit();
    await c.start();
    await pumpEventQueue();
    await c.setCloudVideo(on: true);
    await pumpEventQueue();
    expect(hub.cloudVideoRequests, [(DemoHub.ringDoorId, true)]);
    expect(c.state.camera?.cloudVideo, CloudVideo.on);
    expect(c.state.cloudVideoOff, isFalse);
    expect(engine.opened, hasLength(1));
    expect(c.state.phase, LivePhase.connecting);
    engine.opened.single.play();
    expect(c.state.phase, LivePhase.playing);
    await c.close();
  });

  test('Not now: off on the hub, the calm state, never asked again', () async {
    final c = cubit();
    await c.start();
    await pumpEventQueue();
    await c.setCloudVideo(on: false);
    await pumpEventQueue();
    expect(hub.cloudVideoRequests, [(DemoHub.ringDoorId, false)]);
    expect(c.state.camera?.cloudVideo, CloudVideo.off);
    expect(c.state.cloudVideoOff, isTrue);
    expect(engine.opened, isEmpty);
    await c.close();

    // The next time it's opened: the calm state, no question.
    final again = cubit();
    final effects = <LiveEffect?>[];
    final sub = again.stream.listen((s) => effects.add(s.effect));
    await again.start();
    await pumpEventQueue();
    expect(effects, isNot(contains(LiveEffect.askCloudVideo)));
    expect(again.state.cloudVideoOff, isTrue);
    expect(engine.opened, isEmpty);
    await sub.cancel();
    await again.close();
  });

  test('turned off elsewhere while playing: the video ends at once', () async {
    hub = fakeHub()..addRingCamera(cloudVideo: CloudVideo.on);
    final c = cubit();
    await c.start();
    await pumpEventQueue();
    final conn = engine.opened.single..play();
    expect(c.state.phase, LivePhase.playing);
    // Another phone, or the camera's settings.
    await hub.setCloudVideo(DemoHub.ringDoorId, on: false);
    await pumpEventQueue();
    expect(conn.closed, isTrue);
    expect(c.state.cloudVideoOff, isTrue);
    expect(c.state.effect, isNull, reason: 'off, not ask: no question');
    await c.close();
  });

  test('a member sees the calm state and is never asked', () async {
    hub = fakeHub(role: HubRole.member)..addRingCamera();
    final effects = <LiveEffect?>[];
    final c = cubit();
    final sub = c.stream.listen((s) => effects.add(s.effect));
    expect(c.manages, isFalse);
    await c.start();
    await pumpEventQueue();
    expect(effects, isNot(contains(LiveEffect.askCloudVideo)));
    expect(c.state.cloudVideoOff, isTrue);
    expect(engine.opened, isEmpty);
    await sub.cancel();
    await c.close();
  });

  test("the hub's 409 cloud_video_off shows the calm state", () async {
    hub = fakeHub()..addRingCamera(cloudVideo: CloudVideo.on);
    final c = cubit();
    await c.start();
    await pumpEventQueue();
    engine.opened.single.fail(
      const AppFailure(
        FailureKind.unknown,
        code: LiveCubit.cloudVideoOffCode,
        status: 409,
      ),
    );
    expect(c.state.phase, LivePhase.failed);
    expect(c.state.cloudVideoOff, isTrue);
    await c.close();
  });

  test('a switch the hub refuses says so and stays off', () async {
    hub = _SwitchFails()..addRingCamera();
    final effects = <LiveEffect?>[];
    final c = cubit();
    final sub = c.stream.listen((s) => effects.add(s.effect));
    await c.start();
    await pumpEventQueue();
    await c.setCloudVideo(on: true);
    await pumpEventQueue();
    expect(effects, contains(LiveEffect.cloudVideoFailed));
    expect(c.state.cloudVideoOff, isTrue);
    expect(c.state.cloudBusy, isFalse);
    expect(engine.opened, isEmpty);
    await sub.cancel();
    await c.close();
  });

  test('a local camera never asks', () async {
    final c = LiveCubit(
      hub: hub,
      engine: engine,
      sharer: RecordingSharer(),
      clock: testClock,
      cameraId: DemoHub.livingId,
    );
    await c.start();
    await pumpEventQueue();
    expect(c.state.cloudVideoOff, isFalse);
    expect(engine.opened, hasLength(1));
    await c.close();
  });
}
