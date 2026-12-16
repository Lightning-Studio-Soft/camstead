import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';

/// Demo recording to the hub and the timeline (ADR 0036): the Living Room
/// records 24/7 (with a gap before dawn), the Backyard at night, the rest
/// their events. Pure functions of the time they're given.
abstract final class DemoTimeline {
  static const nights = HoursSchedule([
    ScheduleWindow(days: Weekday.values, start: '22:00', end: '06:00'),
  ]);

  static Map<String, LocalRecordingPlan> plans() => {
    DemoHub.livingId: const LocalRecordingPlan(record: LocalRecord.continuous),
    DemoHub.yardId: const LocalRecordingPlan(
      record: LocalRecord.schedule,
      stream: StreamKind.main,
      retentionDays: 14,
      schedule: nights,
    ),
  };

  /// The Living Room's camera serves one stream at a time (an E1 Pro).
  static bool singleStream(String cameraId) => cameraId == DemoHub.livingId;

  static DateTime _at(DateTime day, int h, int m) =>
      DateTime(day.year, day.month, day.day, h, m).toUtc();

  /// Spans of continuous video on [day] (local midnight), up to [now].
  static List<(DateTime, DateTime)> _spans(
    LocalRecordingPlan plan,
    DateTime day,
    DateTime now,
  ) {
    final from = _at(day, 0, 0);
    final to = _at(day.add(const Duration(days: 1)), 0, 0);
    final spans = switch (plan.record) {
      LocalRecord.continuous => [
        (from, _at(day, 3, 12)),
        (_at(day, 3, 20), to),
      ],
      LocalRecord.schedule => [(from, _at(day, 6, 0)), (_at(day, 22, 0), to)],
      _ => <(DateTime, DateTime)>[],
    };
    return [
      for (final (a, b) in spans)
        if (a.isBefore(now)) (a, b.isAfter(now) ? now : b),
    ];
  }

  static List<TimelineItem> continuous(
    LocalRecordingPlan plan,
    DateTime day,
    DateTime now,
  ) {
    final spans = _spans(plan, day, now);
    return [
      for (final (i, (a, b)) in spans.indexed) ...[
        TimelineContinuous(
          start: a,
          end: b,
          stream: plan.stream,
          segments: (b.difference(a).inSeconds / 60).ceil(),
          recording: !b.isBefore(now),
        ),
        // The camera dropped off the Wi-Fi before dawn.
        if (plan.record == LocalRecord.continuous && i == 0 && spans.length > 1)
          TimelineGap(start: b, end: spans[1].$1, reason: GapReason.noVideo),
      ],
    ];
  }

  /// The minute-long segments from [at] on, as the hub lists them.
  static List<HubClip> segments(
    String cameraId,
    LocalRecordingPlan plan,
    DateTime at,
    DateTime now,
    int limit,
  ) {
    final local = at.toLocal();
    final day = DateTime(local.year, local.month, local.day);
    final out = <HubClip>[];
    for (final days in [0, 1]) {
      for (final (a, b) in _spans(plan, day.add(Duration(days: days)), now)) {
        var t = a;
        while (t.isBefore(b) && out.length < limit) {
          final end = t.add(const Duration(minutes: 1));
          final clipEnd = end.isAfter(b) ? b : end;
          if (clipEnd.isAfter(at)) {
            out.add(
              HubClip(
                id: 'demo-segment-$cameraId-${t.millisecondsSinceEpoch}',
                cameraId: cameraId,
                startedAt: t,
                durationMs: clipEnd.difference(t).inMilliseconds,
                sizeBytes: 3600000,
                recording: !clipEnd.isBefore(now),
                capturing: !clipEnd.isBefore(now),
                expiresAt: t.add(Duration(days: plan.retentionDays)),
                continuous: true,
              ),
            );
          }
          t = end;
        }
      }
    }
    return out;
  }

  static LocalRecordingStatus status(
    LocalRecordingPlan plan,
    DateTime now, {
    required bool online,
  }) {
    if (!plan.record.isContinuous) return const LocalRecordingStatus();
    final local = now.toLocal();
    final wanted = _spans(
      plan,
      DateTime(local.year, local.month, local.day),
      now.add(const Duration(seconds: 1)),
    ).any((s) => !s.$2.isBefore(now));
    final minutes = plan.record == LocalRecord.continuous
        ? plan.retentionDays * 1440 - 8
        : plan.retentionDays * 480;
    return LocalRecordingStatus(
      recording: wanted,
      capturing: wanted && online,
      stream: wanted && online ? plan.stream : null,
      waitingSince: wanted && !online
          ? now.subtract(const Duration(minutes: 4))
          : null,
      reason: wanted && !online ? GapReason.noVideo : null,
      segments: minutes,
      bytes: minutes * (plan.stream == StreamKind.main ? 22500000 : 3600000),
      oldestAt: now.subtract(Duration(days: plan.retentionDays)),
    );
  }
}
