import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// Recording to the hub and one timeline per camera and day (ADR 0036,
/// contracts/hub-api.md → "Recording to the hub", "Timeline"). Schedules
/// are cloud plans' own ([RecordSchedule]). Every type round-trips its
/// fixture in contracts/fixtures/timeline
/// (test/contracts/timeline_fixtures_test.dart).

/// What a camera records to the hub.
enum LocalRecord {
  /// No video: events keep their pictures.
  off,

  /// Each event's clip (the default).
  events,

  /// 24/7, plus event clips.
  continuous,

  /// Continuous while the schedule is on, plus event clips.
  schedule;

  static LocalRecord fromWire(Object? v) =>
      values.firstWhere((r) => r.name == v, orElse: () => events);

  bool get isContinuous => this == continuous || this == schedule;
}

/// A camera's recording to the hub (`PUT /v1/cameras/{id}/local-recording`).
class LocalRecordingPlan extends Equatable {
  const LocalRecordingPlan({
    this.record = LocalRecord.events,
    this.stream = StreamKind.sub,
    this.retentionDays = 7,
    this.schedule,
    this.audio = true,
  });

  factory LocalRecordingPlan.fromJson(Json j) => LocalRecordingPlan(
    record: LocalRecord.fromWire(j['record']),
    stream: StreamKind.fromWire(j['stream']),
    retentionDays: asInt(j['retentionDays'], 7),
    schedule: RecordSchedule.fromJson(j['schedule']),
    // A plan saved before sound was kept reads as on (the default).
    audio: j['audio'] as bool? ?? true,
  );

  /// The days the app offers (the hub takes 1–365).
  static const retentions = [1, 3, 7, 14, 30];

  final LocalRecord record;
  final StreamKind stream;

  /// Days continuous video is kept.
  final int retentionDays;

  /// Only for [LocalRecord.schedule].
  final RecordSchedule? schedule;

  /// The camera's sound in the hub's video of it (event clips, manual
  /// recordings, 24/7).
  final bool audio;

  LocalRecordingPlan copyWith({
    LocalRecord? record,
    StreamKind? stream,
    int? retentionDays,
    RecordSchedule? schedule,
    bool clearSchedule = false,
    bool? audio,
  }) => LocalRecordingPlan(
    record: record ?? this.record,
    stream: stream ?? this.stream,
    retentionDays: retentionDays ?? this.retentionDays,
    schedule: clearSchedule ? null : (schedule ?? this.schedule),
    audio: audio ?? this.audio,
  );

  Json toJson() => {
    'record': record.name,
    'stream': stream.name,
    'retentionDays': retentionDays,
    'schedule': schedule?.toJson(),
    'audio': audio,
  };

  @override
  List<Object?> get props => [record, stream, retentionDays, schedule, audio];
}

/// Why the hub has no continuous video for a while it wanted some.
enum GapReason {
  noVideo('no_video'),
  privacy('privacy'),
  diskFull('disk_full'),
  hubPaused('hub_paused');

  GapReason(this.wire);
  final String wire;

  static GapReason fromWire(Object? v) =>
      values.firstWhere((r) => r.wire == v, orElse: () => noVideo);

  static GapReason? fromWireOrNull(Object? v) => v == null ? null : fromWire(v);
}

/// What a camera's continuous recording is doing now.
class LocalRecordingStatus extends Equatable {
  const LocalRecordingStatus({
    this.recording = false,
    this.capturing = false,
    this.stream,
    this.waitingSince,
    this.reason,
    this.segments = 0,
    this.bytes = 0,
    this.oldestAt,
  });

  factory LocalRecordingStatus.fromJson(Json j) => LocalRecordingStatus(
    recording: j['recording'] == true,
    capturing: j['capturing'] == true,
    stream: j['stream'] == null ? null : StreamKind.fromWire(j['stream']),
    waitingSince: parseTimeOrNull(j['waitingSince']),
    reason: GapReason.fromWireOrNull(j['reason']),
    segments: asInt(j['segments']),
    bytes: asInt(j['bytes']),
    oldestAt: parseTimeOrNull(j['oldestAt']),
  );

  /// Continuous video is wanted now (24/7, or the schedule is on).
  final bool recording;

  /// Video is being written right now.
  final bool capturing;
  final StreamKind? stream;

  /// While [recording] and not [capturing]: since when, and why.
  final DateTime? waitingSince;
  final GapReason? reason;
  final int segments;
  final int bytes;
  final DateTime? oldestAt;

  Json toJson() => {
    'recording': recording,
    'capturing': capturing,
    'stream': stream?.name,
    'waitingSince': formatTimeOrNull(waitingSince),
    'reason': reason?.wire,
    'segments': segments,
    'bytes': bytes,
    'oldestAt': formatTimeOrNull(oldestAt),
  };

  @override
  List<Object?> get props => [
    recording,
    capturing,
    stream,
    waitingSince,
    reason,
    segments,
    bytes,
    oldestAt,
  ];
}

/// Whether the camera's sound can be kept, and who decides.
class LocalAudio extends Equatable {
  const LocalAudio({this.available = false, this.followsCamera = false});

  factory LocalAudio.fromJson(Json j) => LocalAudio(
    available: j['available'] == true,
    followsCamera: j['followsCamera'] == true,
  );

  /// The camera's stream carries audio the hub can keep (AAC-LC).
  final bool available;

  /// The camera has its own Record audio, which decides whether its
  /// streams carry sound at all.
  final bool followsCamera;

  Json toJson() => {'available': available, 'followsCamera': followsCamera};

  @override
  List<Object?> get props => [available, followsCamera];
}

/// `GET /v1/cameras/{id}/local-recording`.
class LocalRecording extends Equatable {
  const LocalRecording({
    required this.plan,
    this.singleStream = false,
    this.continuous = true,
    this.streams = const [StreamKind.sub],
    this.audio,
    this.status = const LocalRecordingStatus(),
  });

  factory LocalRecording.fromJson(Json j) => LocalRecording(
    plan: LocalRecordingPlan.fromJson(asJson(j['plan'])),
    singleStream: j['singleStream'] == true,
    continuous: j['continuous'] != false,
    streams: asStrings(j['streams']).map(StreamKind.fromWire).toList(),
    audio: j['audio'] == null ? null : LocalAudio.fromJson(asJson(j['audio'])),
    status: LocalRecordingStatus.fromJson(asJson(j['status'])),
  );

  final LocalRecordingPlan plan;

  /// The camera serves one stream at a time (the E1 family).
  final bool singleStream;

  /// 24/7 is possible (not a battery camera).
  final bool continuous;
  final List<StreamKind> streams;

  /// Null from an older hub (its video has no sound).
  final LocalAudio? audio;
  final LocalRecordingStatus status;

  LocalRecording copyWith({LocalRecordingPlan? plan}) => LocalRecording(
    plan: plan ?? this.plan,
    singleStream: singleStream,
    continuous: continuous,
    streams: streams,
    audio: audio,
    status: status,
  );

  Json toJson() => {
    'plan': plan.toJson(),
    'singleStream': singleStream,
    'continuous': continuous,
    'streams': streams.map((s) => s.name).toList(),
    if (audio case final a?) 'audio': a.toJson(),
    'status': status.toJson(),
  };

  @override
  List<Object?> get props => [
    plan,
    singleStream,
    continuous,
    streams,
    audio,
    status,
  ];
}

// ---- the timeline ---------------------------------------------------------------

/// One thing on a camera's day.
sealed class TimelineItem extends Equatable {
  const TimelineItem({required this.start, required this.end});

  static TimelineItem fromJson(Json j) {
    final start = parseTime(j['start']);
    DateTime end() => parseTime(j['end']);
    return switch (j['source']) {
      'continuous' => TimelineContinuous(
        start: start,
        end: end(),
        stream: StreamKind.fromWire(j['stream']),
        segments: asInt(j['segments']),
        recording: j['recording'] == true,
      ),
      'clip' => TimelineClip(
        start: start,
        end: end(),
        clipId: j['clipId'] as String,
        kinds: asStrings(j['kinds']),
        manual: j['manual'] == true,
        kept: j['kept'] == true,
        recording: j['recording'] == true,
      ),
      'event' => TimelineEvent(
        start: start,
        endOrNull: parseTimeOrNull(j['end']),
        eventId: j['eventId'] as String,
        kind: j['kind'] as String,
      ),
      'sd' => TimelineSd(
        start: start,
        end: end(),
        recordingId: j['recordingId'] as String,
        stream: StreamKind.fromWire(j['stream']),
      ),
      'cloud' => TimelineCloud(
        start: start,
        end: end(),
        cloudClipId: j['cloudClipId'] as String,
        stream: StreamKind.fromWire(j['stream']),
        kind: CloudClipKind.fromWire(j['kind']),
      ),
      _ => TimelineGap(
        start: start,
        end: end(),
        reason: GapReason.fromWire(j['reason']),
        ongoing: j['ongoing'] == true,
      ),
    };
  }

  final DateTime start;
  final DateTime end;

  bool contains(DateTime t) => !t.isBefore(start) && t.isBefore(end);

  Json toJson();
}

/// Contiguous continuous video on the hub (played segment by segment).
final class TimelineContinuous extends TimelineItem {
  const TimelineContinuous({
    required super.start,
    required super.end,
    required this.stream,
    required this.segments,
    this.recording = false,
  });

  final StreamKind stream;
  final int segments;
  final bool recording;

  @override
  Json toJson() => {
    'source': 'continuous',
    'start': formatTime(start),
    'end': formatTime(end),
    'stream': stream.name,
    'segments': segments,
    'recording': recording,
  };

  @override
  List<Object?> get props => [start, end, stream, segments, recording];
}

/// An event clip or a manual recording on the hub.
final class TimelineClip extends TimelineItem {
  const TimelineClip({
    required super.start,
    required super.end,
    required this.clipId,
    this.kinds = const [],
    this.manual = false,
    this.kept = false,
    this.recording = false,
  });

  final String clipId;
  final List<String> kinds;
  final bool manual;
  final bool kept;
  final bool recording;

  @override
  Json toJson() => {
    'source': 'clip',
    'start': formatTime(start),
    'end': formatTime(end),
    'clipId': clipId,
    'kinds': kinds,
    'manual': manual,
    'kept': kept,
    'recording': recording,
  };

  @override
  List<Object?> get props => [
    start,
    end,
    clipId,
    kinds,
    manual,
    kept,
    recording,
  ];
}

/// An event without video.
final class TimelineEvent extends TimelineItem {
  TimelineEvent({
    required super.start,
    required this.endOrNull,
    required this.eventId,
    required this.kind,
  }) : super(end: endOrNull ?? start.add(const Duration(seconds: 1)));

  /// Null while the event goes on.
  final DateTime? endOrNull;
  final String eventId;
  final String kind;

  @override
  Json toJson() => {
    'source': 'event',
    'start': formatTime(start),
    'end': formatTimeOrNull(endOrNull),
    'eventId': eventId,
    'kind': kind,
  };

  @override
  List<Object?> get props => [start, endOrNull, eventId, kind];
}

/// A recording on the camera's SD card.
final class TimelineSd extends TimelineItem {
  const TimelineSd({
    required super.start,
    required super.end,
    required this.recordingId,
    this.stream = StreamKind.sub,
  });

  final String recordingId;
  final StreamKind stream;

  /// The SD card's own listing type, to play it.
  Recording get recording => Recording(
    id: recordingId,
    start: start,
    end: end,
    sizeBytes: 0,
    stream: stream.name,
  );

  @override
  Json toJson() => {
    'source': 'sd',
    'start': formatTime(start),
    'end': formatTime(end),
    'recordingId': recordingId,
    'stream': stream.name,
  };

  @override
  List<Object?> get props => [start, end, recordingId, stream];
}

/// A clip in Camstead cloud.
final class TimelineCloud extends TimelineItem {
  const TimelineCloud({
    required super.start,
    required super.end,
    required this.cloudClipId,
    required this.stream,
    required this.kind,
  });

  final String cloudClipId;
  final StreamKind stream;
  final CloudClipKind kind;

  @override
  Json toJson() => {
    'source': 'cloud',
    'start': formatTime(start),
    'end': formatTime(end),
    'cloudClipId': cloudClipId,
    'stream': stream.name,
    'kind': kind.name,
  };

  @override
  List<Object?> get props => [start, end, cloudClipId, stream, kind];
}

/// Continuous video was wanted and the hub got none.
final class TimelineGap extends TimelineItem {
  const TimelineGap({
    required super.start,
    required super.end,
    required this.reason,
    this.ongoing = false,
  });

  final GapReason reason;
  final bool ongoing;

  @override
  Json toJson() => {
    'source': 'gap',
    'start': formatTime(start),
    'end': formatTime(end),
    'reason': reason.wire,
    'ongoing': ongoing,
  };

  @override
  List<Object?> get props => [start, end, reason, ongoing];
}

/// Whether a source could be read for the timeline.
enum SourceStatus {
  ok,

  /// Not there: no SD card, no cloud plan.
  off,

  /// There, but not readable now.
  unavailable,

  /// Not asked for.
  skipped;

  static SourceStatus fromWire(Object? v) =>
      values.firstWhere((s) => s.name == v, orElse: () => unavailable);
}

class TimelineSources extends Equatable {
  const TimelineSources({
    this.hub = SourceStatus.ok,
    this.sd = SourceStatus.skipped,
    this.cloud = SourceStatus.skipped,
  });

  factory TimelineSources.fromJson(Json j) => TimelineSources(
    hub: SourceStatus.fromWire(j['hub']),
    sd: SourceStatus.fromWire(j['sd']),
    cloud: SourceStatus.fromWire(j['cloud']),
  );

  final SourceStatus hub;
  final SourceStatus sd;
  final SourceStatus cloud;

  Json toJson() => {'hub': hub.name, 'sd': sd.name, 'cloud': cloud.name};

  @override
  List<Object?> get props => [hub, sd, cloud];
}

/// The sources a timeline request reads (`sources=`).
enum TimelineSource { hub, cloud, sd }

/// `GET /v1/cameras/{id}/timeline?date=YYYY-MM-DD`.
class Timeline extends Equatable {
  const Timeline({
    required this.cameraId,
    required this.date,
    required this.timeZone,
    required this.from,
    required this.to,
    this.items = const [],
    this.sources = const TimelineSources(),
  });

  factory Timeline.fromJson(Json j) => Timeline(
    cameraId: j['cameraId'] as String,
    date: j['date'] as String,
    timeZone: j['timeZone'] as String? ?? 'UTC',
    from: parseTime(j['from']),
    to: parseTime(j['to']),
    items: asJsonList(j['items']).map(TimelineItem.fromJson).toList(),
    sources: TimelineSources.fromJson(asJson(j['sources'])),
  );

  final String cameraId;

  /// The hub's local day (`YYYY-MM-DD`).
  final String date;
  final String timeZone;

  /// The day's first and last instant.
  final DateTime from;
  final DateTime to;
  final List<TimelineItem> items;
  final TimelineSources sources;

  /// [items] from both answers (the hub's own, then the SD card's), in
  /// order, with [other]'s statuses for the sources it read.
  Timeline merge(Timeline other) => Timeline(
    cameraId: cameraId,
    date: date,
    timeZone: timeZone,
    from: from,
    to: to,
    items: [...items, ...other.items]
      ..sort((a, b) => a.start.compareTo(b.start)),
    sources: TimelineSources(
      hub: other.sources.hub == SourceStatus.skipped
          ? sources.hub
          : other.sources.hub,
      sd: other.sources.sd == SourceStatus.skipped
          ? sources.sd
          : other.sources.sd,
      cloud: other.sources.cloud == SourceStatus.skipped
          ? sources.cloud
          : other.sources.cloud,
    ),
  );

  Json toJson() => {
    'cameraId': cameraId,
    'date': date,
    'timeZone': timeZone,
    'from': formatTime(from),
    'to': formatTime(to),
    'items': items.map((i) => i.toJson()).toList(),
    'sources': sources.toJson(),
  };

  @override
  List<Object?> get props => [
    cameraId,
    date,
    timeZone,
    from,
    to,
    items,
    sources,
  ];
}

/// `GET /v1/cameras/{id}/segments?at=&limit=`.
class SegmentPage extends Equatable {
  const SegmentPage(this.segments);

  factory SegmentPage.fromJson(Json j) =>
      SegmentPage(asJsonList(j['segments']).map(HubClip.fromJson).toList());

  final List<HubClip> segments;

  Json toJson() => {'segments': segments.map((s) => s.toJson()).toList()};

  @override
  List<Object?> get props => [segments];
}
