import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/api/dto/week_hours.dart';
import 'package:equatable/equatable.dart';

export 'package:camstead/core/api/dto/week_hours.dart';

/// PTZ presets, guard and patrol; siren and light settings
/// (contracts/hub-api.md). Ranges are the camera's own; what the camera
/// doesn't have is null (or empty).

// ------------------------------------------------------------------ presets

/// A saved position: `PtzRequest.preset(id)` goes there.
class PtzPreset extends Equatable {
  const PtzPreset({required this.id, required this.name});

  factory PtzPreset.fromJson(Json j) =>
      PtzPreset(id: asInt(j['id']), name: j['name'] as String? ?? '');

  final int id;
  final String name;

  Json toJson() => {'id': id, 'name': name};

  @override
  List<Object?> get props => [id, name];
}

/// `GET /v1/cameras/{id}/ptz/presets`.
class PtzPresets extends Equatable {
  const PtzPresets({
    this.presets = const [],
    this.maxPresets = 0,
    this.maxNameLength = 31,
  });

  factory PtzPresets.fromJson(Json j) => PtzPresets(
    presets: asJsonList(j['presets']).map(PtzPreset.fromJson).toList(),
    maxPresets: asInt(j['maxPresets']),
    maxNameLength: asInt(j['maxNameLength'], 31),
  );

  final List<PtzPreset> presets;
  final int maxPresets;

  /// In bytes (UTF-8).
  final int maxNameLength;

  bool get full => presets.length >= maxPresets;

  Json toJson() => {
    'presets': presets.map((p) => p.toJson()).toList(),
    'maxPresets': maxPresets,
    'maxNameLength': maxNameLength,
  };

  @override
  List<Object?> get props => [presets, maxPresets, maxNameLength];
}

/// `POST …/ptz/presets` and `PATCH …/ptz/presets/{id}`.
class PresetRequest extends Equatable {
  const PresetRequest(this.name);

  factory PresetRequest.fromJson(Json j) =>
      PresetRequest(j['name'] as String? ?? '');

  final String name;

  Json toJson() => {'name': name};

  @override
  List<Object?> get props => [name];
}

// -------------------------------------------------------------------- guard

/// `GET /v1/cameras/{id}/ptz/guard`.
class PtzGuard extends Equatable {
  const PtzGuard({
    required this.revision,
    required this.enabled,
    required this.set,
    required this.returnAfter,
  });

  factory PtzGuard.fromJson(Json j) => PtzGuard(
    revision: j['revision'] as String? ?? '',
    enabled: j['enabled'] as bool? ?? false,
    set: j['set'] as bool? ?? false,
    returnAfter: DetectionLevel.fromJson(asJson(j['returnAfter'])),
  );

  final String revision;

  /// It goes back by itself after [returnAfter] seconds.
  final bool enabled;

  /// A guard position is saved.
  final bool set;
  final DetectionLevel returnAfter;

  /// As it will be once [patch] lands.
  PtzGuard applied(GuardPatch patch) => PtzGuard(
    revision: revision,
    enabled: patch.enabled ?? enabled,
    set: set || patch.setHere,
    returnAfter: patch.returnAfter == null
        ? returnAfter
        : returnAfter.withValue(patch.returnAfter!),
  );

  Json toJson() => {
    'revision': revision,
    'enabled': enabled,
    'set': set,
    'returnAfter': returnAfter.toJson(),
  };

  @override
  List<Object?> get props => [revision, enabled, set, returnAfter];
}

/// `PUT /v1/cameras/{id}/ptz/guard`; null stays as it is.
class GuardPatch extends Equatable {
  const GuardPatch({
    required this.revision,
    this.enabled,
    this.returnAfter,
    this.setHere = false,
  });

  factory GuardPatch.fromJson(Json j) => GuardPatch(
    revision: j['revision'] as String? ?? '',
    enabled: j['enabled'] as bool?,
    returnAfter: (j['returnAfter'] as num?)?.toInt(),
    setHere: j['setHere'] as bool? ?? false,
  );

  final String revision;
  final bool? enabled;
  final int? returnAfter;

  /// Saves where the camera points now as the guard position.
  final bool setHere;

  Json toJson() => {
    'revision': revision,
    'enabled': ?enabled,
    'returnAfter': ?returnAfter,
    if (setHere) 'setHere': true,
  };

  @override
  List<Object?> get props => [revision, enabled, returnAfter, setHere];
}

// ------------------------------------------------------------------- patrol

/// The smallest and largest value the camera takes.
class Bounds extends Equatable {
  const Bounds({required this.min, required this.max});

  factory Bounds.fromJson(Json j) =>
      Bounds(min: asInt(j['min']), max: asInt(j['max']));

  final int min;
  final int max;

  int clamp(int v) => v.clamp(min, max);

  Json toJson() => {'min': min, 'max': max};

  @override
  List<Object?> get props => [min, max];
}

class PatrolStop extends Equatable {
  const PatrolStop({
    required this.preset,
    required this.dwellSeconds,
    required this.speed,
  });

  factory PatrolStop.fromJson(Json j) => PatrolStop(
    preset: asInt(j['preset']),
    dwellSeconds: asInt(j['dwellSeconds']),
    speed: asInt(j['speed']),
  );

  final int preset;
  final int dwellSeconds;
  final int speed;

  Json toJson() => {
    'preset': preset,
    'dwellSeconds': dwellSeconds,
    'speed': speed,
  };

  @override
  List<Object?> get props => [preset, dwellSeconds, speed];
}

/// `GET /v1/cameras/{id}/ptz/patrol`: a tour of presets.
class PtzPatrol extends Equatable {
  const PtzPatrol({
    required this.revision,
    required this.running,
    required this.stops,
    required this.dwell,
    required this.speed,
  });

  factory PtzPatrol.fromJson(Json j) => PtzPatrol(
    revision: j['revision'] as String? ?? '',
    running: j['running'] as bool? ?? false,
    stops: asJsonList(j['stops']).map(PatrolStop.fromJson).toList(),
    dwell: Bounds.fromJson(asJson(j['dwell'])),
    speed: Bounds.fromJson(asJson(j['speed'])),
  );

  final String revision;
  final bool running;
  final List<PatrolStop> stops;
  final Bounds dwell;
  final Bounds speed;

  PtzPatrol applied(PatrolPatch patch) => PtzPatrol(
    revision: revision,
    running: patch.running ?? running,
    stops: patch.stops ?? stops,
    dwell: dwell,
    speed: speed,
  );

  Json toJson() => {
    'revision': revision,
    'running': running,
    'stops': stops.map((s) => s.toJson()).toList(),
    'dwell': dwell.toJson(),
    'speed': speed.toJson(),
  };

  @override
  List<Object?> get props => [revision, running, stops, dwell, speed];
}

/// `PUT /v1/cameras/{id}/ptz/patrol`: [stops], when sent, are all of them.
class PatrolPatch extends Equatable {
  const PatrolPatch({required this.revision, this.stops, this.running});

  factory PatrolPatch.fromJson(Json j) => PatrolPatch(
    revision: j['revision'] as String? ?? '',
    stops: j['stops'] == null
        ? null
        : asJsonList(j['stops']).map(PatrolStop.fromJson).toList(),
    running: j['running'] as bool?,
  );

  final String revision;
  final List<PatrolStop>? stops;
  final bool? running;

  Json toJson() => {
    'revision': revision,
    if (stops case final s?) 'stops': s.map((x) => x.toJson()).toList(),
    'running': ?running,
  };

  @override
  List<Object?> get props => [revision, stops, running];
}

// -------------------------------------------------------------------- siren

/// The hours of the week a detection sounds the siren (camera's clock).
class SirenSchedule extends Equatable {
  const SirenSchedule({required this.kind, required this.hours});

  factory SirenSchedule.fromJson(Json j) => SirenSchedule(
    kind: j['kind'] as String? ?? '',
    hours: j['hours'] as String? ?? '',
  );

  /// A detection kind (`motion`, `person`…).
  final String kind;

  /// [weekHours] characters, `1` where it sounds.
  final String hours;

  int get count => '1'.allMatches(hours).length;
  bool get always => hours.isNotEmpty && count == hours.length;
  bool get never => count == 0;

  Json toJson() => {'kind': kind, 'hours': hours};

  @override
  List<Object?> get props => [kind, hours];
}

/// `GET /v1/cameras/{id}/siren-settings`.
class SirenSettings extends Equatable {
  const SirenSettings({
    required this.revision,
    required this.plays,
    this.enabled,
    this.volume,
    this.schedule = const [],
  });

  factory SirenSettings.fromJson(Json j) => SirenSettings(
    revision: j['revision'] as String? ?? '',
    enabled: j['enabled'] as bool?,
    volume: j['volume'] == null
        ? null
        : DetectionLevel.fromJson(asJson(j['volume'])),
    schedule: asJsonList(j['schedule']).map(SirenSchedule.fromJson).toList(),
    plays: DetectionLevel.fromJson(asJson(j['plays'])),
  );

  final String revision;

  /// The camera sounds it on its own alarms; null: no such setting.
  final bool? enabled;

  /// The camera's speaker volume.
  final DetectionLevel? volume;
  final List<SirenSchedule> schedule;

  /// Times it plays when sounded from the app (the hub's).
  final DetectionLevel plays;

  /// The camera has settings of its own (not only [plays]).
  bool get onCamera => enabled != null || volume != null || schedule.isNotEmpty;

  SirenSchedule? scheduleOf(String kind) =>
      schedule.where((s) => s.kind == kind).firstOrNull;

  SirenSettings applied(SirenPatch p) => SirenSettings(
    revision: revision,
    enabled: p.enabled ?? enabled,
    volume: p.volume == null ? volume : volume?.withValue(p.volume!),
    schedule: [
      for (final s in schedule)
        p.schedule?.where((c) => c.kind == s.kind).firstOrNull ?? s,
    ],
    plays: p.plays == null ? plays : plays.withValue(p.plays!),
  );

  Json toJson() => {
    'revision': revision,
    'enabled': ?enabled,
    if (volume case final v?) 'volume': v.toJson(),
    if (schedule.isNotEmpty)
      'schedule': schedule.map((s) => s.toJson()).toList(),
    'plays': plays.toJson(),
  };

  @override
  List<Object?> get props => [revision, enabled, volume, schedule, plays];
}

/// `PUT /v1/cameras/{id}/siren-settings`; [schedule] lists the kinds that
/// change.
class SirenPatch extends Equatable {
  const SirenPatch({
    required this.revision,
    this.enabled,
    this.volume,
    this.schedule,
    this.plays,
  });

  factory SirenPatch.fromJson(Json j) => SirenPatch(
    revision: j['revision'] as String? ?? '',
    enabled: j['enabled'] as bool?,
    volume: (j['volume'] as num?)?.toInt(),
    schedule: j['schedule'] == null
        ? null
        : asJsonList(j['schedule']).map(SirenSchedule.fromJson).toList(),
    plays: (j['plays'] as num?)?.toInt(),
  );

  final String revision;
  final bool? enabled;
  final int? volume;
  final List<SirenSchedule>? schedule;
  final int? plays;

  Json toJson() => {
    'revision': revision,
    'enabled': ?enabled,
    'volume': ?volume,
    if (schedule case final s?) 'schedule': s.map((x) => x.toJson()).toList(),
    'plays': ?plays,
  };

  @override
  List<Object?> get props => [revision, enabled, volume, schedule, plays];
}

// -------------------------------------------------------------------- light

/// When the floodlight comes on by itself.
enum LightMode {
  off,
  motion,
  night,
  schedule,

  /// Set in another app; shown, never written.
  other;

  static LightMode fromWire(Object? v) =>
      values.where((m) => m.name == v).firstOrNull ?? other;
}

/// From [start] to [end] (`HH:MM`, camera's clock).
class LightWindow extends Equatable {
  const LightWindow({required this.start, required this.end});

  factory LightWindow.fromJson(Json j) => LightWindow(
    start: j['start'] as String? ?? '00:00',
    end: j['end'] as String? ?? '00:00',
  );

  final String start;
  final String end;

  Json toJson() => {'start': start, 'end': end};

  @override
  List<Object?> get props => [start, end];
}

class LightTrigger extends Equatable {
  const LightTrigger({required this.kind, required this.on});

  factory LightTrigger.fromJson(Json j) => LightTrigger(
    kind: j['kind'] as String? ?? '',
    on: j['on'] as bool? ?? false,
  );

  final String kind;
  final bool on;

  Json toJson() => {'kind': kind, 'on': on};

  @override
  List<Object?> get props => [kind, on];
}

/// `GET /v1/cameras/{id}/light-settings`.
class LightSettings extends Equatable {
  const LightSettings({
    required this.revision,
    required this.mode,
    this.modes = const [],
    this.brightness,
    this.schedule,
    this.triggers = const [],
    this.duration,
  });

  factory LightSettings.fromJson(Json j) => LightSettings(
    revision: j['revision'] as String? ?? '',
    brightness: j['brightness'] == null
        ? null
        : DetectionLevel.fromJson(asJson(j['brightness'])),
    mode: LightMode.fromWire(j['mode']),
    modes: asStrings(j['modes']).map(LightMode.fromWire).toList(),
    schedule: j['schedule'] == null
        ? null
        : LightWindow.fromJson(asJson(j['schedule'])),
    triggers: asJsonList(j['triggers']).map(LightTrigger.fromJson).toList(),
    duration: j['duration'] == null
        ? null
        : DetectionLevel.fromJson(asJson(j['duration'])),
  );

  final String revision;
  final DetectionLevel? brightness;
  final LightMode mode;
  final List<LightMode> modes;
  final LightWindow? schedule;
  final List<LightTrigger> triggers;

  /// Seconds it stays on after a detection.
  final DetectionLevel? duration;

  LightSettings applied(LightSettingsPatch p) => LightSettings(
    revision: revision,
    brightness: p.brightness == null
        ? brightness
        : brightness?.withValue(p.brightness!),
    mode: p.mode ?? mode,
    modes: modes,
    schedule: p.schedule ?? schedule,
    triggers: [
      for (final t in triggers)
        p.triggers?.where((c) => c.kind == t.kind).firstOrNull ?? t,
    ],
    duration: p.duration == null ? duration : duration?.withValue(p.duration!),
  );

  Json toJson() => {
    'revision': revision,
    if (brightness case final b?) 'brightness': b.toJson(),
    'mode': mode.name,
    'modes': modes.map((m) => m.name).toList(),
    if (schedule case final s?) 'schedule': s.toJson(),
    if (triggers.isNotEmpty)
      'triggers': triggers.map((t) => t.toJson()).toList(),
    if (duration case final d?) 'duration': d.toJson(),
  };

  @override
  List<Object?> get props => [
    revision,
    brightness,
    mode,
    modes,
    schedule,
    triggers,
    duration,
  ];
}

/// `PUT /v1/cameras/{id}/light-settings`; [triggers] lists those that
/// change.
class LightSettingsPatch extends Equatable {
  const LightSettingsPatch({
    required this.revision,
    this.brightness,
    this.mode,
    this.schedule,
    this.triggers,
    this.duration,
  });

  factory LightSettingsPatch.fromJson(Json j) => LightSettingsPatch(
    revision: j['revision'] as String? ?? '',
    brightness: (j['brightness'] as num?)?.toInt(),
    mode: j['mode'] == null ? null : LightMode.fromWire(j['mode']),
    schedule: j['schedule'] == null
        ? null
        : LightWindow.fromJson(asJson(j['schedule'])),
    triggers: j['triggers'] == null
        ? null
        : asJsonList(j['triggers']).map(LightTrigger.fromJson).toList(),
    duration: (j['duration'] as num?)?.toInt(),
  );

  final String revision;
  final int? brightness;
  final LightMode? mode;
  final LightWindow? schedule;
  final List<LightTrigger>? triggers;
  final int? duration;

  Json toJson() => {
    'revision': revision,
    'brightness': ?brightness,
    if (mode case final m?) 'mode': m.name,
    if (schedule case final s?) 'schedule': s.toJson(),
    if (triggers case final t?) 'triggers': t.map((x) => x.toJson()).toList(),
    'duration': ?duration,
  };

  @override
  List<Object?> get props => [
    revision,
    brightness,
    mode,
    schedule,
    triggers,
    duration,
  ];
}
