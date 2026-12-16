import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// Time lapse, built by the hub from the stream's keyframes (ADR 0039,
/// contracts/hub-api.md → "Time lapse"). Every type round-trips its fixture
/// in contracts/fixtures/timelapse/.

/// Every day at [start] (`HH:MM`) in [timeZone] (IANA).
class DailyStart extends Equatable {
  const DailyStart({required this.start, required this.timeZone});

  factory DailyStart.fromJson(Json j) => DailyStart(
    start: j['start'] as String,
    timeZone: j['timeZone'] as String,
  );

  final String start;
  final String timeZone;

  DailyStart copyWith({String? start, String? timeZone}) => DailyStart(
    start: start ?? this.start,
    timeZone: timeZone ?? this.timeZone,
  );

  Json toJson() => {'start': start, 'timeZone': timeZone};

  @override
  List<Object?> get props => [start, timeZone];
}

/// When and how a camera's time lapse is taken.
class TimelapseSettings extends Equatable {
  const TimelapseSettings({
    this.intervalSeconds = 10,
    this.spanMinutes = 60,
    this.fps = 30,
    this.stream = StreamKind.sub,
    this.daily,
  });

  factory TimelapseSettings.fromJson(Json j) => TimelapseSettings(
    intervalSeconds: asInt(j['intervalSeconds'], 10),
    spanMinutes: asInt(j['spanMinutes'], 60),
    fps: asInt(j['fps'], 30),
    stream: StreamKind.fromWire(j['stream']),
    daily: j['daily'] == null ? null : DailyStart.fromJson(asJson(j['daily'])),
  );

  /// The app's choices (the hub takes any in range).
  static const intervals = [5, 10, 30, 60, 300];
  static const spans = [10, 60, 480, 1440, 4320];
  static const rates = [24, 30, 60];

  /// A daily one lasts a day at most.
  static const maxDailySpan = 1440;

  /// One frame every this many seconds.
  final int intervalSeconds;
  final int spanMinutes;

  /// Playback frames a second.
  final int fps;
  final StreamKind stream;

  /// Every day at a local time; null: by hand only.
  final DailyStart? daily;

  /// Frames a whole span gives.
  int get frames => (spanMinutes * 60 / intervalSeconds).ceil();

  /// How long it plays.
  Duration get playback =>
      Duration(milliseconds: (frames * 1000 / fps).round());

  TimelapseSettings copyWith({
    int? intervalSeconds,
    int? spanMinutes,
    int? fps,
    StreamKind? stream,
    DailyStart? daily,
    bool clearDaily = false,
  }) => TimelapseSettings(
    intervalSeconds: intervalSeconds ?? this.intervalSeconds,
    spanMinutes: spanMinutes ?? this.spanMinutes,
    fps: fps ?? this.fps,
    stream: stream ?? this.stream,
    daily: clearDaily ? null : (daily ?? this.daily),
  );

  Json toJson() => {
    'intervalSeconds': intervalSeconds,
    'spanMinutes': spanMinutes,
    'fps': fps,
    'stream': stream.name,
    'daily': daily?.toJson(),
  };

  @override
  List<Object?> get props => [intervalSeconds, spanMinutes, fps, stream, daily];
}

/// A time lapse being taken.
class TimelapseRun extends Equatable {
  const TimelapseRun({
    required this.clipId,
    required this.startedAt,
    required this.endsAt,
    this.frames = 0,
    this.stream = StreamKind.sub,
    this.scheduled = false,
    this.capturing = false,
  });

  factory TimelapseRun.fromJson(Json j) => TimelapseRun(
    clipId: j['clipId'] as String,
    startedAt: parseTime(j['startedAt']),
    endsAt: parseTime(j['endsAt']),
    frames: asInt(j['frames']),
    stream: StreamKind.fromWire(j['stream']),
    scheduled: j['scheduled'] as bool? ?? false,
    capturing: j['capturing'] as bool? ?? false,
  );

  final String clipId;
  final DateTime startedAt;
  final DateTime endsAt;
  final int frames;
  final StreamKind stream;

  /// Started by the daily time.
  final bool scheduled;

  /// Frames are coming.
  final bool capturing;

  TimelapseRun copyWith({int? frames, bool? capturing}) => TimelapseRun(
    clipId: clipId,
    startedAt: startedAt,
    endsAt: endsAt,
    frames: frames ?? this.frames,
    stream: stream,
    scheduled: scheduled,
    capturing: capturing ?? this.capturing,
  );

  Json toJson() => {
    'clipId': clipId,
    'startedAt': formatTime(startedAt),
    'endsAt': formatTime(endsAt),
    'frames': frames,
    'stream': stream.name,
    'scheduled': scheduled,
    'capturing': capturing,
  };

  @override
  List<Object?> get props => [
    clipId,
    startedAt,
    endsAt,
    frames,
    stream,
    scheduled,
    capturing,
  ];
}

/// `GET /v1/cameras/{id}/timelapse`.
class Timelapse extends Equatable {
  const Timelapse({
    this.settings = const TimelapseSettings(),
    this.running,
    this.singleStream = false,
    this.streams = const [StreamKind.sub],
    this.available = true,
  });

  factory Timelapse.fromJson(Json j) => Timelapse(
    settings: TimelapseSettings.fromJson(asJson(j['settings'])),
    running: j['running'] == null
        ? null
        : TimelapseRun.fromJson(asJson(j['running'])),
    singleStream: j['singleStream'] as bool? ?? false,
    streams: asStrings(j['streams']).map(StreamKind.fromWire).toList(),
    available: j['available'] as bool? ?? true,
  );

  final TimelapseSettings settings;
  final TimelapseRun? running;

  /// The camera serves one stream at a time (the E1 family).
  final bool singleStream;
  final List<StreamKind> streams;

  /// False for a battery camera.
  final bool available;

  /// HD can be chosen.
  bool get canHd => streams.contains(StreamKind.main) && !singleStream;

  Timelapse copyWith({
    TimelapseSettings? settings,
    TimelapseRun? running,
    bool clearRunning = false,
  }) => Timelapse(
    settings: settings ?? this.settings,
    running: clearRunning ? null : (running ?? this.running),
    singleStream: singleStream,
    streams: streams,
    available: available,
  );

  Json toJson() => {
    'settings': settings.toJson(),
    'running': running?.toJson(),
    'singleStream': singleStream,
    'streams': streams.map((s) => s.name).toList(),
    'available': available,
  };

  @override
  List<Object?> get props => [
    settings,
    running,
    singleStream,
    streams,
    available,
  ];
}
