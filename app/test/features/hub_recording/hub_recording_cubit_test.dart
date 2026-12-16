import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/demo_timeline.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/hub_recording_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

LocalRecording _withStatus(LocalRecording r, LocalRecordingStatus s) =>
    LocalRecording(
      plan: r.plan,
      singleStream: r.singleStream,
      continuous: r.continuous,
      streams: r.streams,
      audio: r.audio,
      status: s,
    );

/// A hub whose save answers before its recorder took the plan (not
/// recording yet), and whose status then gains a minute per read.
class _LateHub extends FakeHubRepository {
  _LateHub() : super(clock: testClock, bundle: DiskBundle());

  int reads = 0;

  @override
  Future<Result<LocalRecording>> localRecording(String cameraId) async {
    final r = (await super.localRecording(cameraId)).valueOrNull!;
    reads++;
    final continuous = r.plan.record.isContinuous;
    return Ok(
      _withStatus(
        r,
        LocalRecordingStatus(
          recording: continuous,
          capturing: continuous,
          segments: reads,
          bytes: reads * 1000,
        ),
      ),
    );
  }

  @override
  Future<Result<LocalRecording>> setLocalRecording(
    String cameraId,
    LocalRecordingPlan plan,
  ) async {
    final r = (await super.setLocalRecording(cameraId, plan)).valueOrNull!;
    return Ok(_withStatus(r, const LocalRecordingStatus()));
  }
}

void main() {
  late FakeHubRepository hub;
  setUp(() => hub = fakeHub());

  HubRecordingCubit cubit([String camera = DemoHub.livingId]) =>
      HubRecordingCubit(hub, cameraId: camera);

  blocTest<HubRecordingCubit, HubRecordingState>(
    "loads the camera's plan and what it does now",
    build: cubit,
    act: (c) => c.load(),
    verify: (c) {
      final s = c.state;
      expect(s.loading, isFalse);
      expect(s.plan?.record, LocalRecord.continuous);
      expect(s.recording?.status.capturing, isTrue);
      expect(s.recording?.status.segments, greaterThan(0));
      // The Living Room's camera serves one stream at a time.
      expect(s.canHd, isFalse);
      expect(s.canContinuous, isTrue);
    },
  );

  blocTest<HubRecordingCubit, HubRecordingState>(
    'each change is saved at once',
    build: () => cubit(DemoHub.doorId),
    act: (c) async {
      await c.load();
      await c.setRecord(LocalRecord.continuous);
      await c.setStream(StreamKind.main);
      await c.setRetention(30);
    },
    verify: (c) async {
      expect(
        c.state.plan,
        const LocalRecordingPlan(
          record: LocalRecord.continuous,
          stream: StreamKind.main,
          retentionDays: 30,
        ),
      );
      expect(c.state.saving, isFalse);
      final again = (await hub.localRecording(DemoHub.doorId)).valueOrNull;
      expect(again?.plan, c.state.plan, reason: 'the hub has it');
    },
  );

  blocTest<HubRecordingCubit, HubRecordingState>(
    'a schedule needs its hours first',
    build: () => cubit(DemoHub.doorId),
    act: (c) async {
      await c.load();
      // Nothing to save without a schedule: the screen opens the sheet.
      await c.setRecord(LocalRecord.schedule);
      expect(c.state.plan?.record, LocalRecord.events);
      await c.setSchedule(DemoTimeline.nights);
      // Back to events drops the schedule.
      await c.setRecord(LocalRecord.events);
    },
    verify: (c) {
      expect(c.state.plan?.record, LocalRecord.events);
      expect(c.state.plan?.schedule, isNull);
    },
    expect: () => [
      isA<HubRecordingState>().having((s) => s.loading, 'loading', false),
      // Saving the schedule, then its answer.
      isA<HubRecordingState>()
          .having((s) => s.saving, 'saving', true)
          .having((s) => s.plan?.record, 'record', LocalRecord.schedule),
      isA<HubRecordingState>()
          .having((s) => s.saving, 'saving', false)
          .having((s) => s.plan?.schedule, 'schedule', DemoTimeline.nights),
      isA<HubRecordingState>().having((s) => s.saving, 'saving', true),
      isA<HubRecordingState>().having((s) => s.saving, 'saving', false),
    ],
  );

  blocTest<HubRecordingCubit, HubRecordingState>(
    'a single-stream camera records Standard',
    build: cubit,
    act: (c) async {
      await c.load();
      await c.setStream(StreamKind.main);
    },
    verify: (c) => expect(c.state.plan?.stream, StreamKind.sub),
  );

  blocTest<HubRecordingCubit, HubRecordingState>(
    'a refused change comes back as it was',
    build: () => cubit(DemoHub.doorId),
    act: (c) async {
      await c.load();
      await c.setSchedule(const HoursSchedule([]));
    },
    verify: (c) {
      expect(c.state.effect, HubRecordingEffect.failed);
      expect(c.state.plan?.record, LocalRecord.events);
      expect(c.state.failure?.code, 'invalid_request');
    },
  );

  // 2026-10-17, the iOS Simulator on the test camera: Record to this
  // phone said "Waiting for the schedule" through two minutes of 24/7.
  final late = _LateHub();
  blocTest<HubRecordingCubit, HubRecordingState>(
    'while 24/7 is on the status is read again; off, no more',
    build: () => HubRecordingCubit(
      late,
      cameraId: DemoHub.doorId,
      refreshEvery: const Duration(milliseconds: 20),
    ),
    act: (c) async {
      await c.load();
      expect(c.state.plan?.record, LocalRecord.events);
      final before = late.reads;
      await Future<void>.delayed(const Duration(milliseconds: 100));
      expect(late.reads, before, reason: 'events: nothing to follow');
      await c.setRecord(LocalRecord.continuous);
      expect(c.state.recording!.status.capturing, isFalse, reason: 'the save');
      await Future<void>.delayed(const Duration(milliseconds: 100));
      expect(c.state.recording!.status.capturing, isTrue);
      expect(c.state.recording!.status.segments, greaterThan(before));
      await c.setRecord(LocalRecord.events);
      final after = late.reads;
      await Future<void>.delayed(const Duration(milliseconds: 100));
      expect(late.reads, after, reason: 'back to events: no more reads');
    },
  );

  blocTest<HubRecordingCubit, HubRecordingState>(
    'without refreshEvery it reads once',
    build: () => HubRecordingCubit(_LateHub(), cameraId: DemoHub.livingId),
    act: (c) async {
      await c.load();
      await Future<void>.delayed(const Duration(milliseconds: 100));
    },
    verify: (c) => expect(c.state.recording!.status.segments, 1),
  );

  blocTest<HubRecordingCubit, HubRecordingState>(
    "viewers can't see it",
    build: () => HubRecordingCubit(
      fakeHub(role: HubRole.viewer),
      cameraId: DemoHub.livingId,
    ),
    act: (c) => c.load(),
    verify: (c) {
      expect(c.state.recording, isNull);
      expect(c.state.failure?.code, 'forbidden');
    },
  );
}
