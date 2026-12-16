import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// Cloud recording wire types (contracts/recording.md, contracts/hub-api.md →
/// Cloud recording). Shared by the hub's answers and the cloud's plans. Every
/// one round-trips its fixture unchanged
/// (test/contracts/hub_fixtures_test.dart,
/// test/contracts/recording_fixtures_test.dart).

/// A camera's two streams: `main` (HD) and `sub` (Standard).
enum StreamKind {
  main,
  sub;

  static StreamKind fromWire(Object? v) => v == 'main' ? main : sub;
}

/// What a stream records.
enum RecordWhat {
  /// Each event's video.
  events,

  /// 24/7, in 60-second segments.
  continuous,

  /// Continuous while the schedule is on.
  schedule;

  static RecordWhat fromWire(Object? v) =>
      values.firstWhere((r) => r.name == v, orElse: () => events);
}

/// A time window on some days (`HH:MM`, hub time zone). An end before the
/// start runs past midnight; `start == end` is the whole day.
class ScheduleWindow extends Equatable {
  const ScheduleWindow({
    required this.days,
    required this.start,
    required this.end,
  });

  factory ScheduleWindow.fromJson(Json j) => ScheduleWindow(
    days: asStrings(j['days']).map(Weekday.fromWire).toList(),
    start: j['start'] as String,
    end: j['end'] as String,
  );

  final List<Weekday> days;
  final String start;
  final String end;

  /// The whole of each listed day.
  bool get allDay => start == end;

  ScheduleWindow copyWith({List<Weekday>? days, String? start, String? end}) =>
      ScheduleWindow(
        days: days ?? this.days,
        start: start ?? this.start,
        end: end ?? this.end,
      );

  Json toJson() => {
    'days': days.map((d) => d.name).toList(),
    'start': start,
    'end': end,
  };

  @override
  List<Object?> get props => [days, start, end];
}

/// When a `schedule` stream records.
sealed class RecordSchedule extends Equatable {
  const RecordSchedule();

  static RecordSchedule? fromJson(Object? v) {
    if (v is! Map) return null;
    final j = v.cast<String, dynamic>();
    return switch (j['kind']) {
      'mode' => ModeSchedule(HubMode.fromWire(j['mode'])),
      _ => HoursSchedule(
        asJsonList(j['rules']).map(ScheduleWindow.fromJson).toList(),
      ),
    };
  }

  Json toJson();
}

/// During these windows.
final class HoursSchedule extends RecordSchedule {
  const HoursSchedule(this.rules);
  final List<ScheduleWindow> rules;

  @override
  Json toJson() => {
    'kind': 'hours',
    'rules': rules.map((r) => r.toJson()).toList(),
  };

  @override
  List<Object?> get props => [rules];
}

/// While the hub is in [mode].
final class ModeSchedule extends RecordSchedule {
  const ModeSchedule(this.mode);
  final HubMode mode;

  @override
  Json toJson() => {'kind': 'mode', 'mode': mode.name};

  @override
  List<Object?> get props => [mode];
}

/// The plan of one stream of a camera.
class StreamPlan extends Equatable {
  const StreamPlan({
    required this.stream,
    required this.record,
    required this.retentionDays,
    this.schedule,
  });

  factory StreamPlan.fromJson(Json j) => StreamPlan(
    stream: StreamKind.fromWire(j['stream']),
    record: RecordWhat.fromWire(j['record']),
    retentionDays: asInt(j['retentionDays'], 7),
    schedule: RecordSchedule.fromJson(j['schedule']),
  );

  /// The retentions a plan can choose, in days.
  static const retentions = [1, 3, 7, 14, 30, 60, 90];

  final StreamKind stream;
  final RecordWhat record;
  final int retentionDays;

  /// Only for [RecordWhat.schedule].
  final RecordSchedule? schedule;

  StreamPlan copyWith({
    RecordWhat? record,
    int? retentionDays,
    RecordSchedule? schedule,
    bool clearSchedule = false,
  }) => StreamPlan(
    stream: stream,
    record: record ?? this.record,
    retentionDays: retentionDays ?? this.retentionDays,
    schedule: clearSchedule ? null : (schedule ?? this.schedule),
  );

  Json toJson() => {
    'stream': stream.name,
    'record': record.name,
    'retentionDays': retentionDays,
    'schedule': schedule?.toJson(),
  };

  @override
  List<Object?> get props => [stream, record, retentionDays, schedule];
}

/// A field of [CameraUsage] that still holds a default.
enum UsageField {
  mainBps,
  subBps,
  eventsPerDay,
  eventSecondsPerDay,
  awayPermille;

  static UsageField? fromWire(Object? v) =>
      values.where((f) => f.name == v).firstOrNull;
}

/// What the hub measured of a camera, for the price.
class CameraUsage extends Equatable {
  const CameraUsage({
    required this.mainBps,
    required this.subBps,
    required this.eventsPerDay,
    required this.eventSecondsPerDay,
    required this.awayPermille,
    this.estimated = const [],
  });

  factory CameraUsage.fromJson(Json j) => CameraUsage(
    mainBps: asInt(j['mainBps']),
    subBps: asInt(j['subBps']),
    eventsPerDay: asInt(j['eventsPerDay']),
    eventSecondsPerDay: asInt(j['eventSecondsPerDay']),
    awayPermille: asInt(j['awayPermille']),
    estimated: asStrings(j['estimated'])
        .map(UsageField.fromWire)
        .nonNulls
        .toList(),
  );

  /// Nothing measured yet (contracts/recording.md defaults).
  static const defaults = CameraUsage(
    mainBps: 3000000,
    subBps: 512000,
    eventsPerDay: 50,
    eventSecondsPerDay: 1250,
    awayPermille: 500,
    estimated: UsageField.values,
  );

  final int mainBps;
  final int subBps;
  final int eventsPerDay;
  final int eventSecondsPerDay;

  /// Share of time in Away, 0–1000.
  final int awayPermille;
  final List<UsageField> estimated;

  int bps(StreamKind s) => s == StreamKind.main ? mainBps : subBps;

  Json toJson() => {
    'mainBps': mainBps,
    'subBps': subBps,
    'eventsPerDay': eventsPerDay,
    'eventSecondsPerDay': eventSecondsPerDay,
    'awayPermille': awayPermille,
    'estimated': estimated.map((f) => f.name).toList(),
  };

  @override
  List<Object?> get props => [
    mainBps,
    subBps,
    eventsPerDay,
    eventSecondsPerDay,
    awayPermille,
    estimated,
  ];
}

/// A camera's cloud recording on the hub.
enum CloudCameraState {
  active,

  /// No uploads; clips playable until `deleteAt`.
  ended,

  /// No plan.
  off;

  static CloudCameraState fromWire(Object? v) =>
      values.firstWhere((s) => s.name == v, orElse: () => off);
}

class UploadStatus extends Equatable {
  const UploadStatus({
    this.pending = 0,
    this.uploaded = 0,
    this.uploadedBytes = 0,
    this.lastUploadAt,
    this.lastError,
  });

  factory UploadStatus.fromJson(Json j) => UploadStatus(
    pending: asInt(j['pending']),
    uploaded: asInt(j['uploaded']),
    uploadedBytes: asInt(j['uploadedBytes']),
    lastUploadAt: parseTimeOrNull(j['lastUploadAt']),
    lastError: j['lastError'] as String?,
  );

  final int pending;
  final int uploaded;
  final int uploadedBytes;
  final DateTime? lastUploadAt;
  final String? lastError;

  Json toJson() => {
    'pending': pending,
    'uploaded': uploaded,
    'uploadedBytes': uploadedBytes,
    'lastUploadAt': formatTimeOrNull(lastUploadAt),
    'lastError': lastError,
  };

  @override
  List<Object?> get props => [
    pending,
    uploaded,
    uploadedBytes,
    lastUploadAt,
    lastError,
  ];
}

/// One camera in `GET /v1/cloud-recording`.
class CloudRecordingCamera extends Equatable {
  const CloudRecordingCamera({
    required this.cameraId,
    required this.state,
    required this.usage,
    this.streams = const [],
    this.recording = const [],
    this.singleStream = false,
    this.endedAt,
    this.deleteAt,
    this.upload = const UploadStatus(),
    this.selfUpload = false,
  });

  factory CloudRecordingCamera.fromJson(Json j) => CloudRecordingCamera(
    cameraId: j['cameraId'] as String,
    state: CloudCameraState.fromWire(j['state']),
    streams: asJsonList(j['streams']).map(StreamPlan.fromJson).toList(),
    recording: asStrings(j['recording']).map(StreamKind.fromWire).toList(),
    singleStream: j['singleStream'] as bool? ?? false,
    endedAt: parseTimeOrNull(j['endedAt']),
    deleteAt: parseTimeOrNull(j['deleteAt']),
    usage: CameraUsage.fromJson(asJson(j['usage'])),
    upload: j['upload'] is Map
        ? UploadStatus.fromJson(asJson(j['upload']))
        : const UploadStatus(),
    selfUpload: j['selfUpload'] as bool? ?? false,
  );

  final String cameraId;
  final CloudCameraState state;
  final List<StreamPlan> streams;

  /// Streams writing a segment now.
  final List<StreamKind> recording;

  /// The camera serves one stream at a time: a plan has one stream.
  final bool singleStream;
  final DateTime? endedAt;
  final DateTime? deleteAt;
  final CameraUsage usage;
  final UploadStatus upload;

  /// The camera uploads its own video (Phone only, ADR 0034).
  final bool selfUpload;

  Json toJson() => {
    'cameraId': cameraId,
    'state': state.name,
    'streams': streams.map((s) => s.toJson()).toList(),
    'recording': recording.map((s) => s.name).toList(),
    'singleStream': singleStream,
    'endedAt': formatTimeOrNull(endedAt),
    'deleteAt': formatTimeOrNull(deleteAt),
    'usage': usage.toJson(),
    'upload': upload.toJson(),
    if (selfUpload) 'selfUpload': true,
  };

  @override
  List<Object?> get props => [
    cameraId,
    state,
    streams,
    recording,
    singleStream,
    endedAt,
    deleteAt,
    usage,
    upload,
    selfUpload,
  ];
}

/// `GET /v1/cloud-recording`: what the hub uploads, and what it measured.
class CloudRecording extends Equatable {
  const CloudRecording({
    required this.available,
    this.checkedAt,
    this.lastError,
    this.timeZone = 'UTC',
    this.cameras = const [],
  });

  factory CloudRecording.fromJson(Json j) => CloudRecording(
    available: j['available'] as bool? ?? false,
    checkedAt: parseTimeOrNull(j['checkedAt']),
    lastError: j['lastError'] as String?,
    timeZone: j['timeZone'] as String? ?? 'UTC',
    cameras: asJsonList(j['cameras'])
        .map(CloudRecordingCamera.fromJson)
        .toList(),
  );

  /// The hub's helper offers cloud recording.
  final bool available;
  final DateTime? checkedAt;
  final String? lastError;
  final String timeZone;
  final List<CloudRecordingCamera> cameras;

  CloudRecordingCamera? camera(String id) =>
      cameras.where((c) => c.cameraId == id).firstOrNull;

  Json toJson() => {
    'available': available,
    'checkedAt': formatTimeOrNull(checkedAt),
    'lastError': lastError,
    'timeZone': timeZone,
    'cameras': cameras.map((c) => c.toJson()).toList(),
  };

  @override
  List<Object?> get props => [
    available,
    checkedAt,
    lastError,
    timeZone,
    cameras,
  ];
}

enum CloudClipKind {
  event,
  continuous;

  static CloudClipKind fromWire(Object? v) => v == 'event' ? event : continuous;
}

/// A clip in the bucket (`GET /v1/cameras/{id}/cloud-clips?date=`).
class CloudClip extends Equatable {
  const CloudClip({
    required this.id,
    required this.cameraId,
    required this.stream,
    required this.kind,
    required this.startedAt,
    required this.durationMs,
    required this.sizeBytes,
    this.sealed = true,
  });

  factory CloudClip.fromJson(Json j) => CloudClip(
    id: j['id'] as String,
    cameraId: j['cameraId'] as String,
    stream: StreamKind.fromWire(j['stream']),
    kind: CloudClipKind.fromWire(j['kind']),
    startedAt: parseTime(j['startedAt']),
    durationMs: asInt(j['durationMs']),
    sizeBytes: asInt(j['sizeBytes']),
    sealed: j['sealed'] as bool? ?? false,
  );

  /// Opaque; plays at `GET /v1/cameras/{cameraId}/cloud-clips/{id}`.
  final String id;
  final String cameraId;
  final StreamKind stream;
  final CloudClipKind kind;
  final DateTime startedAt;
  final int durationMs;
  final int sizeBytes;

  /// Encrypted by the hub; it decrypts while playing.
  final bool sealed;

  Duration get duration => Duration(milliseconds: durationMs);

  Json toJson() => {
    'id': id,
    'cameraId': cameraId,
    'stream': stream.name,
    'kind': kind.name,
    'startedAt': formatTime(startedAt),
    'durationMs': durationMs,
    'sizeBytes': sizeBytes,
    'sealed': sealed,
  };

  @override
  List<Object?> get props => [
    id,
    cameraId,
    stream,
    kind,
    startedAt,
    durationMs,
    sizeBytes,
    sealed,
  ];
}

class CloudClipList extends Equatable {
  const CloudClipList(this.clips);

  factory CloudClipList.fromJson(Json j) =>
      CloudClipList(asJsonList(j['clips']).map(CloudClip.fromJson).toList());

  final List<CloudClip> clips;

  Json toJson() => {'clips': clips.map((c) => c.toJson()).toList()};

  @override
  List<Object?> get props => [clips];
}

/// One key of the account's keyring as the hub inside the app gets it
/// (contracts/recording.md → Playing). [seed] is a private key: never logged.
class CloudRecordingKey extends Equatable {
  const CloudRecordingKey({required this.keyId, required this.seed});

  factory CloudRecordingKey.fromJson(Json j) =>
      CloudRecordingKey(keyId: j['keyId'] as String, seed: j['seed'] as String);

  final String keyId;
  final String seed;

  Json toJson() => {'keyId': keyId, 'seed': seed};

  @override
  String toString() => 'CloudRecordingKey($keyId)';

  @override
  List<Object?> get props => [keyId, seed];
}

/// `PUT /v1/cloud-recording/keys` (owner, the hub inside the app only): the
/// keys `CSA1` clips are opened with. The hub keeps them in memory.
class CloudRecordingKeys extends Equatable {
  const CloudRecordingKeys(this.keys);

  factory CloudRecordingKeys.fromJson(Json j) => CloudRecordingKeys(
    asJsonList(j['keys']).map(CloudRecordingKey.fromJson).toList(),
  );

  final List<CloudRecordingKey> keys;

  bool has(String keyId) => keys.any((k) => k.keyId == keyId);

  Json toJson() => {'keys': keys.map((k) => k.toJson()).toList()};

  @override
  String toString() => 'CloudRecordingKeys(${keys.length})';

  @override
  List<Object?> get props => [keys];
}
