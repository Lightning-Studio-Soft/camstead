import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// One camera's events in the window, by kind.
class CameraEventCounts extends Equatable {
  const CameraEventCounts({
    required this.cameraId,
    required this.total,
    this.kinds = const {},
  });

  factory CameraEventCounts.fromJson(Json j) => CameraEventCounts(
    cameraId: j['cameraId'] as String,
    total: asInt(j['total']),
    kinds: {
      for (final e in asJson(j['kinds'] ?? const <String, Object>{}).entries)
        e.key: asInt(e.value),
    },
  );

  final String cameraId;
  final int total;

  /// A kind without events is left out.
  final Map<String, int> kinds;

  Json toJson() => {'cameraId': cameraId, 'total': total, 'kinds': kinds};

  @override
  List<Object?> get props => [cameraId, total, kinds];
}

/// `GET /v1/events/counts` (ADR 0123): how many events started in
/// [since] <= t < [until], the window the hub really counted.
class EventCounts extends Equatable {
  const EventCounts({
    required this.since,
    required this.until,
    this.cameras = const [],
  });

  factory EventCounts.fromJson(Json j) => EventCounts(
    since: parseTime(j['since']),
    until: parseTime(j['until']),
    cameras: asJsonList(j['cameras']).map(CameraEventCounts.fromJson).toList(),
  );

  final DateTime since;
  final DateTime until;
  final List<CameraEventCounts> cameras;

  CameraEventCounts? of(String cameraId) =>
      cameras.where((c) => c.cameraId == cameraId).firstOrNull;

  Json toJson() => {
    'since': formatTime(since),
    'until': formatTime(until),
    'cameras': [for (final c in cameras) c.toJson()],
  };

  @override
  List<Object?> get props => [since, until, cameras];
}
