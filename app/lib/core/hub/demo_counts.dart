import 'package:camstead/core/api/dto/event_counts_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';

/// The demo's yard camera was tuned two days ago, so its Detection page
/// shows a day before and after (ADR 0123).
DateTime? demoTunedAt(String cameraId, DateTime now) =>
    cameraId == DemoHub.yardId ? now.subtract(const Duration(days: 2)) : null;

/// A day on each demo camera: the front door faces a street, so it's the
/// busy one.
Map<String, int> _day(String cameraId, {required bool tuned}) =>
    switch (cameraId) {
      DemoHub.doorId => const {
        Detection.motion: 371,
        Detection.person: 28,
        Detection.visitor: 13,
      },
      DemoHub.yardId when !tuned => const {
        Detection.motion: 236,
        Detection.person: 18,
        Detection.pet: 31,
      },
      DemoHub.yardId => const {
        Detection.motion: 29,
        Detection.person: 17,
        Detection.pet: 18,
      },
      _ => const {Detection.motion: 22, Detection.person: 14},
    };

/// The demo's `GET /v1/events/counts`; [days] replaces what a day holds.
EventCounts demoEventCounts(
  List<String> cameraIds, {
  required DateTime now,
  required DateTime since,
  required DateTime until,
  Map<String, Map<String, int>>? days,
}) {
  final share = until.difference(since).inMinutes / (24 * 60);
  return EventCounts(
    since: since,
    until: until,
    cameras: [
      for (final id in cameraIds)
        () {
          final at = demoTunedAt(id, now);
          final day = days != null
              ? days[id] ?? const <String, int>{}
              : _day(id, tuned: at != null && until.isAfter(at));
          final kinds = {
            for (final e in day.entries)
              if ((e.value * share).round() case final n when n > 0) e.key: n,
          };
          return CameraEventCounts(
            cameraId: id,
            total: kinds.values.fold(0, (a, b) => a + b),
            kinds: kinds,
          );
        }(),
    ],
  );
}
