import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/timeline_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

/// The demo hub without cloud clips.
class _NoCloud extends FakeHubRepository {
  _NoCloud() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<Timeline>> timeline(
    String cameraId,
    DateTime day, {
    Set<TimelineSource> sources = const {
      TimelineSource.hub,
      TimelineSource.cloud,
      TimelineSource.sd,
    },
  }) => super.timeline(
    cameraId,
    day,
    sources: sources.difference({TimelineSource.cloud}),
  );
}

void main() {
  TimelineCubit cubit([String camera = DemoHub.livingId]) =>
      TimelineCubit(fakeHub(), cameraId: camera, clock: testClock);

  final local = testNow.toLocal();
  final today = DateTime(local.year, local.month, local.day);
  DateTime at(int h, int m) =>
      DateTime(today.year, today.month, today.day, h, m).toUtc();

  group('TimelineCubit', () {
    blocTest<TimelineCubit, TimelineState>(
      'today from every source: the hub and the cloud first, then the card',
      build: cubit,
      act: (c) => c.load(),
      expect: () => [
        isA<TimelineState>().having((s) => s.loading, 'loading', true),
        isA<TimelineState>()
            .having((s) => s.loadingCard, 'card', true)
            .having(
              (s) => s.items.whereType<TimelineSd>(),
              'no card yet',
              isEmpty,
            ),
        isA<TimelineState>()
            .having((s) => s.loadingCard, 'card', false)
            .having(
              (s) => s.items.whereType<TimelineSd>(),
              'the card',
              isNotEmpty,
            ),
      ],
      verify: (c) {
        final s = c.state;
        expect(s.day, today);
        expect(
          s.timeline?.sources,
          const TimelineSources(sd: SourceStatus.ok, cloud: SourceStatus.ok),
        );
        final runs = s.items.whereType<TimelineContinuous>().toList();
        expect(runs, hasLength(2), reason: 'a gap before dawn');
        expect(runs.last.recording, isTrue, reason: 'still recording now');
        expect(s.items.whereType<TimelineGap>(), hasLength(1));
        expect(s.items.whereType<TimelineCloud>(), isNotEmpty);
        expect(s.hasVideo, isTrue);
      },
    );

    test('the best source plays: the hub before the cloud and the card', () {
      final items = <TimelineItem>[
        TimelineSd(start: at(8, 0), end: at(8, 1), recordingId: 'sd'),
        TimelineCloud(
          start: at(8, 0),
          end: at(8, 1),
          cloudClipId: 'c',
          stream: StreamKind.sub,
          kind: CloudClipKind.event,
        ),
        TimelineContinuous(
          start: at(7, 0),
          end: at(8, 0),
          stream: StreamKind.sub,
          segments: 60,
        ),
        TimelineClip(start: at(7, 30), end: at(7, 31), clipId: 'clip'),
        TimelineGap(start: at(9, 0), end: at(10, 0), reason: GapReason.noVideo),
      ];
      expect(TimelineCubit.pick(items, at(7, 30)), isA<TimelineContinuous>());
      expect(TimelineCubit.pick(items, at(8, 0)), isA<TimelineCloud>());
      // Only the card: it plays.
      expect(
        TimelineCubit.pick(items.whereType<TimelineSd>().toList(), at(8, 0)),
        isA<TimelineSd>(),
      );
      // In a gap: the nearest video (the cloud ends closest).
      expect(TimelineCubit.pick(items, at(9, 30)), isA<TimelineCloud>());
      expect(TimelineCubit.pick(const [], at(9, 30)), isNull);
    });

    test(
      'scrubbing moves the playhead; letting go plays that minute',
      () async {
        final c = cubit();
        await c.load();
        c.scrub(at(14, 30));
        expect(c.state.at, at(14, 30));
        expect(c.state.source, isNull, reason: 'nothing loads while dragging');
        await c.playAt(at(14, 30).add(const Duration(seconds: 25)));
        final s = c.state;
        expect(s.playing, isA<TimelineContinuous>());
        expect(s.segment?.continuous, isTrue);
        expect(s.segment?.startedAt, at(14, 30));
        expect(s.offset, const Duration(seconds: 25));
        expect(s.source, isA<ClipAsset>());
        // The player's position moves the playhead.
        c.position(const Duration(seconds: 40));
        expect(c.state.at, at(14, 30).add(const Duration(seconds: 40)));
        // At its end, the next minute.
        await c.ended();
        expect(c.state.segment?.startedAt, at(14, 31));
        expect(c.state.offset, Duration.zero);
        await c.close();
      },
    );

    test('the card and the cloud play their own clips', () async {
      // The hub keeps the Living Room's events only: where its cloud has
      // the moment too, the cloud plays (faster than the card) ...
      final hub = fakeHub();
      await hub.setLocalRecording(DemoHub.livingId, const LocalRecordingPlan());
      final both = TimelineCubit(
        hub,
        cameraId: DemoHub.livingId,
        clock: testClock,
      );
      await both.load();
      final first = both.state.items.whereType<TimelineSd>().first;
      await both.playAt(first.start);
      expect(both.state.playing, isA<TimelineCloud>());
      await both.close();
      // ... and without it, the card.
      final cardOnly = _NoCloud();
      await cardOnly.setLocalRecording(
        DemoHub.livingId,
        const LocalRecordingPlan(),
      );
      final c = TimelineCubit(
        cardOnly,
        cameraId: DemoHub.livingId,
        clock: testClock,
      );
      await c.load();
      final sd = c.state.items.whereType<TimelineSd>().first;
      await c.playAt(sd.start.add(const Duration(seconds: 5)));
      expect(c.state.playing, sd);
      expect(c.state.offset, const Duration(seconds: 5));
      expect(c.state.source, isA<ClipAsset>());
      await c.close();
      // The front door's cloud clips.
      final door = cubit(DemoHub.doorId);
      await door.load();
      final cloud = door.state.items.whereType<TimelineCloud>().first;
      await door.playAt(cloud.start);
      expect(door.state.playing, cloud);
      expect(door.state.source, isNotNull);
      await door.close();
    });

    blocTest<TimelineCubit, TimelineState>(
      'another day: the whole of it',
      build: cubit,
      act: (c) async {
        await c.load();
        await c.selectDay(today.subtract(const Duration(days: 1)));
      },
      verify: (c) {
        final s = c.state;
        expect(s.day, today.subtract(const Duration(days: 1)));
        final runs = s.items.whereType<TimelineContinuous>().toList();
        expect(runs.last.end, s.timeline!.to, reason: 'to midnight');
        expect(runs.last.recording, isFalse);
        expect(s.at, isNull);
      },
    );

    blocTest<TimelineCubit, TimelineState>(
      'a camera recording only events, with no card or cloud',
      build: () => cubit(DemoHub.garageId),
      act: (c) => c.load(),
      verify: (c) {
        final s = c.state;
        expect(s.items.whereType<TimelineContinuous>(), isEmpty);
        expect(s.timeline?.sources.sd, SourceStatus.off);
        expect(s.timeline?.sources.cloud, SourceStatus.off);
      },
    );

    test('a video picked from the list plays, whatever else has it', () async {
      final hub = fakeHub();
      await hub.setLocalRecording(DemoHub.livingId, const LocalRecordingPlan());
      final c = TimelineCubit(
        hub,
        cameraId: DemoHub.livingId,
        clock: testClock,
      );
      await c.load();
      // The cloud has this moment too (a tap there plays the cloud's).
      final sd = c.state.items.whereType<TimelineSd>().first;
      expect(TimelineCubit.pick(c.state.items, sd.start), isA<TimelineCloud>());
      await c.playItem(sd);
      expect(c.state.playing, sd);
      expect(c.state.offset, Duration.zero, reason: 'from its start');
      expect(c.state.source, isA<ClipAsset>());
      // Gaps and events have nothing to play.
      final before = c.state;
      await c.playItem(
        TimelineGap(start: at(9, 0), end: at(10, 0), reason: GapReason.noVideo),
      );
      expect(c.state, before);
      await c.close();
    });
  });

  group('a busy card', () {
    blocTest<TimelineCubit, TimelineState>(
      'read again after each wait, then shown',
      build: () => TimelineCubit(
        _CardFails(2),
        cameraId: DemoHub.livingId,
        clock: testClock,
        cardRetries: const [
          Duration(milliseconds: 10),
          Duration(milliseconds: 10),
        ],
      ),
      act: (c) => c.load(),
      wait: const Duration(milliseconds: 200),
      verify: (c) {
        expect((c.hub as _CardFails).reads, 3);
        expect(c.state.retryingCard, isFalse);
        expect(c.state.cardUnreachable, isFalse);
        expect(c.state.timeline?.sources.sd, SourceStatus.ok);
        expect(c.state.items.whereType<TimelineSd>(), isNotEmpty);
      },
    );

    blocTest<TimelineCubit, TimelineState>(
      'one that never answers: tried a few times, then said once',
      build: () => TimelineCubit(
        _CardFails(99),
        cameraId: DemoHub.livingId,
        clock: testClock,
        cardRetries: const [
          Duration(milliseconds: 10),
          Duration(milliseconds: 10),
        ],
      ),
      act: (c) => c.load(),
      wait: const Duration(milliseconds: 200),
      verify: (c) {
        expect((c.hub as _CardFails).reads, 3, reason: 'once, then twice');
        expect(c.state.cardUnreachable, isTrue);
        // The hub's own video is all there.
        expect(c.state.items.whereType<TimelineContinuous>(), isNotEmpty);
      },
    );

    blocTest<TimelineCubit, TimelineState>(
      'closed meanwhile: no more reads',
      build: () => TimelineCubit(
        _CardFails(99),
        cameraId: DemoHub.livingId,
        clock: testClock,
        cardRetries: const [Duration(milliseconds: 50)],
      ),
      act: (c) async {
        await c.load();
        await c.close();
        await Future<void>.delayed(const Duration(milliseconds: 100));
      },
      verify: (c) => expect((c.hub as _CardFails).reads, 1),
    );
  });
}

/// The demo hub, whose card doesn't answer its first [failures] reads.
class _CardFails extends FakeHubRepository {
  _CardFails(this.failures) : super(clock: testClock, bundle: DiskBundle());
  int failures;
  int reads = 0;

  @override
  Future<Result<Timeline>> timeline(
    String cameraId,
    DateTime day, {
    Set<TimelineSource> sources = const {
      TimelineSource.hub,
      TimelineSource.cloud,
      TimelineSource.sd,
    },
  }) async {
    if (sources.contains(TimelineSource.sd)) {
      reads++;
      if (failures-- > 0) {
        return const Err(AppFailure(FailureKind.cameraOffline));
      }
    }
    return await super.timeline(cameraId, day, sources: sources);
  }
}
