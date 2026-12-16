import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart' show Camera;
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_module.dart';
import 'package:camstead/features/cloud_recording/data/fake_recording_cloud.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/camera_cloud_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_recording_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import 'bundle_and_link_test.dart' show covers, storage;

/// A cloud that never answers.
class _Silent extends FakeRecordingCloud {
  _Silent() : super(clock: testClock);

  @override
  Future<Result<RecordingEntitlement>> plans() =>
      Completer<Result<RecordingEntitlement>>().future;
}

/// A cloud whose next answer comes late, with what it had when asked.
class _Late extends FakeRecordingCloud {
  _Late() : super(clock: testClock);

  Completer<void>? hold;

  @override
  Future<Result<RecordingEntitlement>> plans() async {
    final wait = hold;
    hold = null;
    final r = await super.plans();
    await wait?.future;
    return r;
  }
}

/// What a camera's page says of its cloud recording (2026-12-15): the
/// account's word for this camera alone, never a guess.
void main() {
  late FakeHubRepository hub;
  late DemoRecording demo;

  setUp(() {
    hub = fakeHub();
    demo = DemoRecording(testClock);
  });

  Camera camera(String id) =>
      DemoHub.cameras(testNow).firstWhere((c) => c.id == id);

  CameraCloudCubit build(String id, {FakeRecordingCloud? cloud}) =>
      CameraCloudCubit(
        hub: hub,
        cloud: cloud ?? demo.cloud,
        cameraId: id,
        checksHub: false,
        patience: const Duration(milliseconds: 200),
      );

  test('nothing is known until the cloud answers', () async {
    final c = build(DemoHub.yardId);
    expect(c.state.loading, isTrue);
    expect(c.state.known, isFalse);
    await c.close();
  });

  test('no plan: off, with nothing of its own', () async {
    final c = build(DemoHub.yardId);
    await c.load(camera(DemoHub.yardId));
    expect(c.state.known, isTrue);
    expect(c.state.loading, isFalse);
    expect(c.state.status, CloudStatus.off);
    expect(c.state.ownPlan, isFalse);
    expect(c.state.inBundle, isFalse);
    await c.close();
  });

  test('its own plan: recording, with the plan to show', () async {
    final c = build(DemoHub.livingId);
    await c.load(camera(DemoHub.livingId));
    expect(c.state.status, CloudStatus.active);
    expect(c.state.ownPlan, isTrue);
    expect(c.state.plan?.priceCents, 129);
    expect(c.state.inBundle, isFalse);
    await c.close();
  });

  test("the demo's Front Door records on its own plan", () async {
    final c = build(DemoHub.doorId);
    await c.load(camera(DemoHub.doorId));
    expect(c.state.status, CloudStatus.active);
    expect(c.state.ownPlan, isTrue);
    expect(c.state.plan?.askedStreams.map((s) => s.retentionDays).toList(), [
      30,
    ]);
    await c.close();
  });

  test('a plan that ended says so', () async {
    await demo.cloud.remove(DemoHub.hubId, DemoHub.doorId);
    final c = build(DemoHub.doorId);
    await c.load(camera(DemoHub.doorId));
    expect(c.state.status, CloudStatus.ended);
    expect(c.state.plan?.deleteAt, isNotNull);
    await c.close();
  });

  test('the bundle records it, and says for how long', () async {
    demo.cloud
      ..bundle = storage
      ..covered = [covers(DemoHub.yardId)];
    final c = build(DemoHub.yardId);
    await c.load(camera(DemoHub.yardId));
    expect(c.state.hasBundle, isTrue);
    expect(c.state.inBundle, isTrue);
    expect(c.state.status, CloudStatus.included);
    expect(c.state.canCover, isTrue);
    expect(c.state.keepDays, 30);
    await c.close();
  });

  test('the switch leaves it out and puts it back', () async {
    demo.cloud
      ..bundle = storage
      ..covered = [covers(DemoHub.yardId)];
    final c = build(DemoHub.yardId);
    await c.load(camera(DemoHub.yardId));
    await c.cover(on: false);
    expect(c.state.status, CloudStatus.leftOut);
    expect(c.state.covering, isFalse);
    expect(demo.cloud.covered.single.state, CoveredState.off);
    expect(hub.cloudRefreshes, 1);
    await c.cover(on: true);
    expect(c.state.status, CloudStatus.included);
    await c.close();
  });

  test('a read from before the switch never undoes what it shows', () async {
    final cloud = _Late()
      ..bundle = storage
      ..covered = [covers(DemoHub.yardId)];
    final c = build(DemoHub.yardId, cloud: cloud);
    await c.load(camera(DemoHub.yardId));
    final late = cloud.hold = Completer<void>();
    final reading = c.load(camera(DemoHub.yardId));
    await c.cover(on: false);
    late.complete();
    await reading;
    expect(c.state.status, CloudStatus.leftOut);
    await c.close();
  });

  test('leaving it out buys and cancels nothing', () async {
    demo.cloud
      ..bundle = storage
      ..covered = [covers(DemoHub.yardId)];
    final before = demo.cloud.subscription?.product;
    final c = build(DemoHub.yardId);
    await c.load(camera(DemoHub.yardId));
    await c.cover(on: false);
    expect(demo.cloud.subscription?.product, before);
    expect(demo.cloud.saved, isEmpty);
    await c.close();
  });

  test('a bundle its hub has not reported the camera to: starting', () async {
    demo.cloud
      ..bundle = storage
      ..covered = [];
    final c = build(DemoHub.yardId);
    await c.load(camera(DemoHub.yardId));
    expect(c.state.inBundle, isTrue);
    expect(c.state.status, CloudStatus.starting);
    expect(c.state.canCover, isFalse);
    // The switch does nothing it can't.
    await c.cover(on: false);
    expect(demo.cloud.covered, isEmpty);
    await c.close();
  });

  test('a bundle and a plan of its own: the plan keeps it', () async {
    demo.cloud
      ..bundle = storage
      ..covered = [covers(DemoHub.livingId, state: CoveredState.ownPlan)];
    final c = build(DemoHub.livingId);
    await c.load(camera(DemoHub.livingId));
    expect(c.state.ownPlan, isTrue);
    expect(c.state.inBundle, isFalse);
    await c.close();
  });

  test('a cloud that does not answer leaves it unknown', () async {
    demo.cloud.offline = true;
    final c = build(DemoHub.livingId);
    await c.load(camera(DemoHub.livingId));
    expect(c.state.known, isFalse);
    expect(c.state.loading, isFalse);
    expect(c.state.failure?.kind, FailureKind.offline);
    await c.close();
  });

  test('a cloud that never answers is given up on', () async {
    final c = build(DemoHub.livingId, cloud: _Silent());
    await c.load(camera(DemoHub.livingId));
    expect(c.state.known, isFalse);
    expect(c.state.loading, isFalse);
    expect(c.state.failure, isNotNull);
    await c.close();
  });

  test('a refusal to switch is told and nothing changes', () async {
    demo.cloud
      ..bundle = storage
      ..covered = [covers(DemoHub.yardId)];
    final c = build(DemoHub.yardId);
    await c.load(camera(DemoHub.yardId));
    demo.cloud.offline = true;
    await c.cover(on: false);
    expect(c.state.coverFailure?.kind, FailureKind.offline);
    expect(c.state.coverFailureId, 1);
    expect(c.state.status, CloudStatus.included);
    expect(c.state.covering, isFalse);
    await c.close();
  });
}
