import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_module.dart';
import 'package:camstead/features/cloud_recording/data/fake_recording_cloud.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';
import 'package:camstead/features/cloud_recording/domain/recording_purchases.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_recording_cubit.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

/// A hub whose asks the test answers: [onAsk] runs on each.
class _AskedHub extends FakeHubRepository {
  _AskedHub() : super(clock: testClock, bundle: DiskBundle());
  void Function(int ask)? onAsk;

  @override
  Future<Result<CloudRecording>> refreshCloudRecording() {
    onAsk?.call(cloudRefreshes + 1);
    return super.refreshCloudRecording();
  }
}

void main() {
  late FakeHubRepository hub;
  late DemoRecording demo;

  setUp(() {
    hub = fakeHub();
    demo = DemoRecording(testClock);
  });

  CloudRecordingCubit build({FakeRecordingCloud? cloud}) => CloudRecordingCubit(
    hub: hub,
    cloud: cloud ?? demo.cloud,
    purchases: demo.purchases,
  );

  test('every camera: recording or off', () async {
    final c = build();
    await c.load();
    final s = c.state;
    expect(s.loading, isFalse);
    expect(s.signedOut, isFalse);
    expect(s.unavailable, isFalse);
    final rows = {for (final r in s.rows) r.cameraId: r};
    expect(rows.length, 4);
    final living = rows[DemoHub.livingId]!;
    expect(living.status, CloudStatus.active);
    expect(living.priceCents, 129);
    expect(living.hasClips, isTrue);
    final door = rows[DemoHub.doorId]!;
    expect(door.status, CloudStatus.active);
    expect(door.hasClips, isTrue);
    expect(rows[DemoHub.yardId]!.status, CloudStatus.off);
    expect(rows[DemoHub.garageId]!.status, CloudStatus.off);
    expect(s.planned, 2);
    expect(s.paidCents, 299);
    await c.close();
  });

  test('a plan that ended: ended, with its clips', () async {
    demo = DemoRecording(testClock, doorEnded: true);
    hub.cloudRecordingState = DemoHub.cloudRecording(testNow, doorEnded: true);
    final c = build();
    await c.load();
    final door = c.state.rows.firstWhere((r) => r.cameraId == DemoHub.doorId);
    expect(door.status, CloudStatus.ended);
    expect(
      door.deleteAt,
      DemoHub.doorEndedAt(testNow).add(const Duration(days: 30)),
    );
    expect(c.state.planned, 1);
    expect(c.state.paidCents, 129);
    await c.close();
  });

  test('a camera waiting for payment', () async {
    demo.purchases.completes = false;
    await demo.cloud.put(
      DemoHub.hubId,
      DemoHub.yardId,
      RecordingCameraRequest(
        name: 'Back Yard',
        streams: const [
          StreamPlan(
            stream: StreamKind.sub,
            record: RecordWhat.continuous,
            retentionDays: 7,
          ),
        ],
        usage: DemoHub.cloudUsage(DemoHub.yardId),
      ),
    );
    final c = build();
    await c.load();
    final yard = c.state.rows.firstWhere((r) => r.cameraId == DemoHub.yardId);
    expect(yard.status, CloudStatus.pending);
    expect(yard.priceCents, greaterThan(129));
    expect(c.state.planned, 3);
    await c.close();
  });

  test('a lapse ends every plan; the hub still lists the cameras', () async {
    demo.cloud.setState(PlanState.refunded);
    final c = build();
    await c.load();
    final living = c.state.rows.firstWhere(
      (r) => r.cameraId == DemoHub.livingId,
    );
    expect(living.status, CloudStatus.ended);
    expect(living.deleteAt, testNow.add(const Duration(days: 30)));
    expect(c.state.paidCents, isNull);
    expect(c.state.planned, 0);
    await c.close();
  });

  test('signed out, or a helper without cloud recording', () async {
    final cloud = FakeRecordingCloud(clock: testClock)..signedIn = false;
    final c = build(cloud: cloud);
    await c.load();
    expect(c.state.signedOut, isTrue);
    hub.cloudRecordingState = CloudRecording(
      available: false,
      checkedAt: testNow,
      lastError: 'this helper has no cloud recording',
    );
    cloud.signedIn = true;
    await c.load();
    expect(c.state.unavailable, isTrue);
    await c.close();
  });

  test('an ask the helper refused (401) is not "doesn\'t offer it"', () async {
    // Right after linking: the hub never had an answer, only an error.
    hub.cloudRecordingState = const CloudRecording(
      available: false,
      lastError: 'the helper answered 401 Unauthorized',
    );
    final c = build();
    await c.load();
    expect(c.state.unavailable, isFalse);
    await c.close();
  });

  blocTest<CloudRecordingCubit, CloudRecordingState>(
    'refresh makes the hub ask the cloud, then reads everything again',
    build: build,
    act: (c) => c.refresh(),
    verify: (c) {
      expect(hub.cloudRefreshes, 1);
      expect(c.state.refreshing, isFalse);
      expect(c.state.rows, isNotEmpty);
    },
  );

  test(
    'Phone only: cameras that upload themselves, and one that needs a hub',
    () async {
      final c = CloudRecordingCubit(
        hub: hub,
        cloud: demo.cloud,
        purchases: demo.purchases,
        phoneOnly: true,
      );
      await c.load();
      CloudCameraRow row(String id) =>
          c.state.rows.firstWhere((r) => r.cameraId == id);
      expect(row(DemoHub.livingId).needsHub, isFalse, reason: 'its camera can');
      expect(row(DemoHub.doorId).needsHub, isTrue, reason: "a doorbell can't");
      await c.close();
      // With a hub, nothing does.
      final withHub = build();
      await withHub.load();
      expect(withHub.state.rows.any((r) => r.needsHub), isFalse);
      await withHub.close();
    },
  );

  test('manage opens the store', () async {
    final store = FakeRecordingPurchases();
    final c = CloudRecordingCubit(
      hub: hub,
      cloud: demo.cloud,
      purchases: store,
    );
    await c.manage();
    expect(store.managed, 1);
    await c.close();
  });

  group('paid for, and the hub has not heard', () {
    late _AskedHub asked;
    const looks = [Duration(milliseconds: 1), Duration(milliseconds: 1)];

    CoveredCamera covers(String id, {CoveredState? state}) => CoveredCamera(
      hubId: DemoHub.hubId,
      cameraId: id,
      name: id,
      state: state ?? CoveredState.active,
      streams: const [],
    );
    // The hub has every other camera's plan: only the yard's is news.
    CloudRecording hubSays(CloudCameraState yard) => CloudRecording(
      available: true,
      checkedAt: testNow,
      cameras: [
        for (final c in DemoHub.cloudRecording(testNow).cameras)
          CloudRecordingCamera(
            cameraId: c.cameraId,
            state: c.cameraId == DemoHub.yardId
                ? yard
                : CloudCameraState.active,
            usage: c.usage,
          ),
      ],
    );
    CloudCameraRow yard(CloudRecordingCubit c) =>
        c.state.rows.firstWhere((r) => r.cameraId == DemoHub.yardId);

    setUp(() {
      asked = _AskedHub()..cloudRecordingState = hubSays(CloudCameraState.off);
      demo = DemoRecording(testClock)
        ..cloud.bundle = const StorageUse(usedBytes: 0, capBytes: 600000000000)
        ..cloud.covered = [
          for (final c in DemoHub.cameras(testNow)) covers(c.id),
        ];
    });
    CloudRecordingCubit follow() => CloudRecordingCubit(
      hub: asked,
      cloud: demo.cloud,
      purchases: demo.purchases,
      looks: looks,
    );
    Future<void> waited() =>
        Future<void>.delayed(const Duration(milliseconds: 80));

    /// Waits for [done] (the looks run on real timers, so how long they take
    /// depends on the machine), up to 10 s.
    Future<void> until(bool Function() done) async {
      for (var i = 0; i < 2000 && !done(); i++) {
        await Future<void>.delayed(const Duration(milliseconds: 5));
      }
    }

    test('never counted as recorded; asked once, then Retry', () async {
      final seen = <CloudRecordingState>[];
      final c = follow();
      final sub = c.stream.listen(seen.add);
      await c.load();
      await until(() => c.state.late);
      expect(seen.map((s) => s.recorded), everyElement(lessThan(4)));
      expect(yard(c).status, CloudStatus.starting);
      expect(asked.cloudRefreshes, 1);
      expect((c.state.waiting, c.state.late), (true, true));
      // Retry, and the hub has it now.
      asked.onAsk = (_) =>
          asked.cloudRecordingState = hubSays(CloudCameraState.active);
      await c.retry();
      expect(asked.cloudRefreshes, 2);
      expect(yard(c).status, CloudStatus.included);
      expect(c.state.late, isFalse);
      await sub.cancel();
      await c.close();
    });

    test('the hub has it: nothing is asked', () async {
      asked.cloudRecordingState = hubSays(CloudCameraState.active);
      final c = follow();
      await c.load();
      expect(yard(c).status, CloudStatus.included);
      expect(c.state.recorded, 4);
      expect(asked.cloudRefreshes, 0);
      await c.close();
    });

    test('left out, with the hub still recording: asked', () async {
      asked
        ..cloudRecordingState = hubSays(CloudCameraState.active)
        ..onAsk = (_) =>
            asked.cloudRecordingState = hubSays(CloudCameraState.off);
      demo.cloud.covered = [
        for (final c in DemoHub.cameras(testNow))
          covers(c.id, state: c.id == DemoHub.yardId ? CoveredState.off : null),
      ];
      final c = follow();
      await c.load();
      await until(() => asked.cloudRefreshes >= 1);
      await waited();
      expect(asked.cloudRefreshes, 1);
      expect(c.state.outOfStep, isFalse);
      await c.close();
    });

    test('the hub out of reach: nothing is claimed either way', () async {
      final c = CloudRecordingCubit(
        hub: _DeafHub(),
        cloud: demo.cloud,
        purchases: demo.purchases,
        looks: looks,
      );
      await c.load();
      await waited();
      expect(c.state.hubKnown, isFalse);
      expect((c.state.waiting, c.state.late), (false, false));
      await c.close();
    });

    test('left while it waits: no more looks', () async {
      final c = follow();
      await c.load();
      await c.close();
      await waited();
      expect(asked.cloudRefreshes, lessThanOrEqualTo(1));
    });
  });
}

/// Reachable for its cameras' names only.
class _DeafHub extends FakeHubRepository {
  _DeafHub() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<CloudRecording>> cloudRecording() async =>
      const Err(AppFailure(FailureKind.offline));

  @override
  Future<Result<CloudRecording>> refreshCloudRecording() async =>
      const Err(AppFailure(FailureKind.offline));
}
