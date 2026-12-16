import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// Exporting a span of continuous video and the SD card's week
/// (contracts/hub-api.md, 2026-10-17: "Exporting a span of continuous
/// video", "The card's recording schedule"). Every type round-trips its
/// fixture in contracts/fixtures/clips (test/contracts/clips_fixtures_test.dart).

/// The longest span one export takes.
const maxExportSpan = Duration(hours: 1);

/// `POST /v1/cameras/{id}/exports`.
class ExportRequest extends Equatable {
  const ExportRequest({required this.from, required this.to, this.stream});

  factory ExportRequest.fromJson(Json j) => ExportRequest(
    from: parseTime(j['from']),
    to: parseTime(j['to']),
    stream: j['stream'] == null ? null : StreamKind.fromWire(j['stream']),
  );

  final DateTime from;
  final DateTime to;

  /// Null: the one with the most video in the span.
  final StreamKind? stream;

  Json toJson() => {
    'from': formatTime(from),
    'to': formatTime(to),
    if (stream case final s?) 'stream': s.name,
  };

  @override
  List<Object?> get props => [from, to, stream];
}

/// Where an export is.
enum ExportState {
  preparing,
  ready,
  failed;

  static ExportState fromWire(Object? v) =>
      values.firstWhere((s) => s.name == v, orElse: () => failed);
}

/// `GET /v1/exports/{id}`: one MP4 joined from a camera's minutes.
class VideoExport extends Equatable {
  const VideoExport({
    required this.id,
    required this.cameraId,
    required this.state,
    required this.from,
    required this.to,
    this.error,
    this.stream = StreamKind.sub,
    this.startedAt,
    this.durationMs = 0,
    this.sizeBytes = 0,
    this.segments = 0,
    this.skippedMs = 0,
    this.audio = false,
    this.expiresAt,
  });

  factory VideoExport.fromJson(Json j) => VideoExport(
    id: j['id'] as String,
    cameraId: j['cameraId'] as String,
    state: ExportState.fromWire(j['state']),
    error: j['error'] as String?,
    from: parseTime(j['from']),
    to: parseTime(j['to']),
    stream: StreamKind.fromWire(j['stream']),
    startedAt: parseTimeOrNull(j['startedAt']),
    durationMs: asInt(j['durationMs']),
    sizeBytes: asInt(j['sizeBytes']),
    segments: asInt(j['segments']),
    skippedMs: asInt(j['skippedMs']),
    audio: j['audio'] == true,
    expiresAt: parseTimeOrNull(j['expiresAt']),
  );

  final String id;
  final String cameraId;
  final ExportState state;

  /// An error code when [state] is failed (`disk_full`, …).
  final String? error;
  final DateTime from;
  final DateTime to;
  final StreamKind stream;

  /// Where the video begins (its first keyframe), once ready.
  final DateTime? startedAt;
  final int durationMs;
  final int sizeBytes;
  final int segments;

  /// Holes in the span left out (gaps, the other stream's minutes).
  final int skippedMs;

  /// It has a sound track.
  final bool audio;
  final DateTime? expiresAt;

  bool get ready => state == ExportState.ready;

  Json toJson() => {
    'id': id,
    'cameraId': cameraId,
    'state': state.name,
    'error': error,
    'from': formatTime(from),
    'to': formatTime(to),
    'stream': stream.name,
    'startedAt': formatTimeOrNull(startedAt),
    'durationMs': durationMs,
    'sizeBytes': sizeBytes,
    'segments': segments,
    'skippedMs': skippedMs,
    'audio': audio,
    'expiresAt': formatTimeOrNull(expiresAt),
  };

  @override
  List<Object?> get props => [
    id,
    cameraId,
    state,
    error,
    from,
    to,
    stream,
    startedAt,
    durationMs,
    sizeBytes,
    segments,
    skippedMs,
    audio,
    expiresAt,
  ];
}

/// `GET /v1/cameras/{id}/sd-schedule`: when the camera records to its card,
/// hour by hour, per trigger (`motion`, `person`, `vehicle`, `pet`, and
/// `timer` around the clock).
class SdSchedule extends Equatable {
  const SdSchedule({
    required this.revision,
    this.schedule = const [],
    this.streams = const [StreamKind.main, StreamKind.sub],
  });

  factory SdSchedule.fromJson(Json j) => SdSchedule(
    revision: j['revision'] as String,
    schedule: asJsonList(j['schedule']).map(AlarmWeek.fromJson).toList(),
    streams: asStrings(j['streams']).map(StreamKind.fromWire).toList(),
  );

  final String revision;
  final List<AlarmWeek> schedule;

  /// What the card records each time (Reolink: both streams).
  final List<StreamKind> streams;

  AlarmWeek? weekOf(String trigger) =>
      schedule.where((w) => w.trigger == trigger).firstOrNull;

  /// With [changes] in place (what's shown while a save is out).
  SdSchedule applied(List<AlarmWeek> changes) => SdSchedule(
    revision: revision,
    schedule: weeksWith(schedule, changes),
    streams: streams,
  );

  Json toJson() => {
    'revision': revision,
    'schedule': schedule.map((w) => w.toJson()).toList(),
    'streams': streams.map((s) => s.name).toList(),
  };

  @override
  List<Object?> get props => [revision, schedule, streams];
}

/// `PUT /v1/cameras/{id}/sd-schedule`: only the weeks that change.
class SdSchedulePatch extends Equatable {
  const SdSchedulePatch({required this.revision, required this.schedule});

  factory SdSchedulePatch.fromJson(Json j) => SdSchedulePatch(
    revision: j['revision'] as String,
    schedule: asJsonList(j['schedule']).map(AlarmWeek.fromJson).toList(),
  );

  final String revision;
  final List<AlarmWeek> schedule;

  Json toJson() => {
    'revision': revision,
    'schedule': schedule.map((w) => w.toJson()).toList(),
  };

  @override
  List<Object?> get props => [revision, schedule];
}
