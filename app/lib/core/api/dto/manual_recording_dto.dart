import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:equatable/equatable.dart';

/// `GET/POST /v1/cameras/{id}/recording` (contracts → Manual recording).
class ManualRecording extends Equatable {
  const ManualRecording({
    this.clip,
    this.canStop = false,
    this.limitSeconds = 120,
    this.limitBytes,
  });
  factory ManualRecording.fromJson(Map<String, dynamic> j) => ManualRecording(
    clip: j['clip'] == null
        ? null
        : HubClip.fromJson(j['clip'] as Map<String, dynamic>),
    canStop: j['canStop'] as bool,
    limitSeconds: j['limitSeconds'] as int,
    limitBytes: j['limitBytes'] as int?,
  );
  final HubClip? clip;
  final bool canStop;

  /// How long it may run (1800 s on a hub that keeps sound; 120 s before).
  final int limitSeconds;

  /// The size it stops at (2 GiB); null from an older hub (60 MiB, video
  /// only).
  final int? limitBytes;

  /// The hub keeps the camera's sound in it (a hub with the longer limits).
  bool get withSound => limitBytes != null;

  /// A recording runs on the hub (starting, capturing or waiting).
  bool get active => clip?.recording ?? false;

  /// The hub is writing video: the timer counts from `clip.startedAt`.
  bool get capturing => active && clip!.capturing;

  /// Pressed, and waiting for the stream's next keyframe: nothing is
  /// recorded yet, so stopping now keeps nothing.
  bool get starting => active && !clip!.capturing && clip!.durationMs == 0;

  /// It recorded, then the camera stopped sending video.
  bool get waiting => active && !clip!.capturing && clip!.durationMs > 0;

  /// Nothing recording, with the same limits.
  ManualRecording get idle =>
      ManualRecording(limitSeconds: limitSeconds, limitBytes: limitBytes);

  ManualRecording withClip(HubClip clip) => ManualRecording(
    clip: clip,
    canStop: canStop,
    limitSeconds: limitSeconds,
    limitBytes: limitBytes,
  );

  Map<String, dynamic> toJson() => {
    'clip': clip?.toJson(),
    'canStop': canStop,
    'limitSeconds': limitSeconds,
    if (limitBytes != null) 'limitBytes': limitBytes,
  };
  @override
  List<Object?> get props => [clip, canStop, limitSeconds, limitBytes];
}

class ManualRecordRequest {
  const ManualRecordRequest(this.stream);
  factory ManualRecordRequest.fromJson(Map<String, dynamic> j) =>
      ManualRecordRequest(j['stream'] as String);
  final String stream;
  Map<String, dynamic> toJson() => {'stream': stream};
}

/// Why a manual recording ended on its own (`recordingStopped`).
enum RecordingStopReason {
  timeLimit('time_limit'),
  sizeLimit('size_limit'),
  diskFull('disk_full'),
  privacy('privacy'),
  // ---- media and storage (2026-10-17)
  /// The camera's picture changed (a new resolution or other encoder
  /// settings).
  streamChanged('stream_changed');

  RecordingStopReason(this.wire);
  final String wire;

  /// Null for a reason this app doesn't know.
  static RecordingStopReason? fromWire(Object? v) =>
      values.where((r) => r.wire == v).firstOrNull;
}
