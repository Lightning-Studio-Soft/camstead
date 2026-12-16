import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_clips_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

/// A 24/7 day: a 60-second segment every minute from 06:00 to 08:59.
class _AllDayHub extends FakeHubRepository {
  _AllDayHub() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<List<int>>> cloudClipDays(
    String cameraId,
    DateTime month,
  ) async => const Ok([4]);

  @override
  Future<Result<List<CloudClip>>> cloudClips(
    String cameraId,
    DateTime day,
  ) async {
    final start = DateTime(2026, 10, 4, 6);
    return Ok([
      for (var i = 0; i < 180; i++)
        CloudClip(
          id: 'r7~sub~2026-10-04~$i',
          cameraId: cameraId,
          stream: StreamKind.sub,
          kind: CloudClipKind.continuous,
          startedAt: start.add(Duration(minutes: i)).toUtc(),
          durationMs: 60000,
          sizeBytes: 3645000,
        ),
    ]);
  }
}

class _NoCloud extends FakeHubRepository {
  _NoCloud() : super(clock: testClock, bundle: DiskBundle());

  static const _err = AppFailure(
    FailureKind.unknown,
    code: 'cloud_unavailable',
    status: 409,
  );

  @override
  Future<Result<List<int>>> cloudClipDays(
    String cameraId,
    DateTime month,
  ) async => const Err(_err);
}

void main() {
  late RecordingSharer sharer;

  setUp(() => sharer = RecordingSharer());

  CloudClipsCubit build(HubRepository hub, String cameraId) => CloudClipsCubit(
    hub,
    cameraId: cameraId,
    clock: testClock,
    sharer: sharer,
  );

  test('days newest first, the newest day open', () async {
    final c = build(fakeHub(), DemoHub.livingId);
    await c.load();
    final s = c.state;
    expect(s.days.first, DateTime(2026, 10, 4));
    expect(s.days.length, 4);
    expect(s.day, s.days.first);
    expect(s.clips, isNotEmpty);
    expect(
      s.clips.first.startedAt.isAfter(s.clips.last.startedAt),
      isTrue,
      reason: 'newest first',
    );
    expect(s.byHour, isFalse);
    expect(s.shown, s.clips);
    await c.close();
  });

  test(
    'Retry shows it is asking again, though the answer is the same',
    () async {
      final c = build(_NoCloud(), 'cam');
      await c.load();
      expect(c.state.unavailable, isTrue);
      final seen = <bool>[];
      final sub = c.stream.listen((s) => seen.add(s.loading));
      const hold = Duration(milliseconds: 80);
      final again = c.load(atLeast: hold);
      // The hub has answered by now; the loading still shows.
      await Future<void>.delayed(hold ~/ 4);
      expect(seen, [true]);
      await again;
      await Future<void>.delayed(Duration.zero);
      expect(seen, [true, false]);
      expect(c.state.unavailable, isTrue);
      await sub.cancel();
      await c.close();
    },
  );

  blocTest<CloudClipsCubit, CloudClipsState>(
    'playing a clip downloads it, then it can be shared',
    build: () => build(fakeHub(), DemoHub.livingId),
    act: (c) async {
      await c.load();
      await c.play(c.state.clips.first);
      await c.share();
    },
    verify: (c) {
      expect(c.state.source, isA<ClipAsset>());
      expect(c.state.progress, isNull);
      expect(sharer.shared.single, startsWith('camstead-20261004-'));
    },
  );

  test('a 24/7 day lists one hour at a time', () async {
    final c = build(_AllDayHub(), DemoHub.livingId);
    await c.load();
    expect(c.state.clips.length, 180);
    expect(c.state.byHour, isTrue);
    expect(c.state.hours, [8, 7, 6]);
    expect(c.state.hour, 8);
    expect(c.state.shown.length, 60);
    c.selectHour(6);
    expect(c.state.shown.every((x) => x.startedAt.toLocal().hour == 6), isTrue);
    await c.close();
  });

  test(
    'a camera without clips, and a hub that can’t reach the cloud',
    () async {
      final none = build(fakeHub(), DemoHub.yardId);
      await none.load();
      expect(none.state.days, isEmpty);
      expect(none.state.unavailable, isFalse);
      await none.close();

      final off = build(_NoCloud(), DemoHub.livingId);
      await off.load();
      expect(off.state.unavailable, isTrue);
      await off.close();
    },
  );
}
