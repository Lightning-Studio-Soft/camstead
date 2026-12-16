import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// Detection settings and privacy masks (contracts/hub-api.md, "Detection
/// settings" and "Privacy masks"). Ranges are the camera's own; a setting
/// the camera doesn't have is null (or empty).

/// A number and the range the camera reported for it.
class DetectionLevel extends Equatable {
  const DetectionLevel({
    required this.value,
    required this.min,
    required this.max,
  });

  factory DetectionLevel.fromJson(Json j) => DetectionLevel(
    value: asInt(j['value']),
    min: asInt(j['min']),
    max: asInt(j['max']),
  );

  final int value;
  final int min;
  final int max;

  bool accepts(int v) => v >= min && v <= max;

  DetectionLevel withValue(int v) =>
      DetectionLevel(value: v, min: min, max: max);

  Json toJson() => {'value': value, 'min': min, 'max': max};

  @override
  List<Object?> get props => [value, min, max];
}

/// The camera's grid over the picture: [cells] row by row from the top
/// left, `1` where detections count.
class DetectionZone extends Equatable {
  const DetectionZone({
    required this.cols,
    required this.rows,
    required this.cells,
  });

  factory DetectionZone.fromJson(Json j) => DetectionZone(
    cols: asInt(j['cols']),
    rows: asInt(j['rows']),
    cells: j['cells'] as String,
  );

  /// Every cell on, or off.
  factory DetectionZone.filled(int cols, int rows, {required bool on}) =>
      DetectionZone(
        cols: cols,
        rows: rows,
        cells: (on ? '1' : '0') * (cols * rows),
      );

  final int cols;
  final int rows;
  final String cells;

  bool on(int col, int row) => cells.codeUnitAt(row * cols + col) == 0x31;

  /// How many cells count.
  int get count => '1'.allMatches(cells).length;

  /// The share of the picture that counts, 0–1.
  double get coverage => cells.isEmpty ? 0 : count / cells.length;

  bool get whole => count == cells.length;

  /// A grid this size: one `0` or `1` per cell.
  bool accepts(String next) =>
      next.length == cols * rows && RegExp(r'^[01]*$').hasMatch(next);

  DetectionZone withCells(String next) =>
      DetectionZone(cols: cols, rows: rows, cells: next);

  Json toJson() => {'cols': cols, 'rows': rows, 'cells': cells};

  @override
  List<Object?> get props => [cols, rows, cells];
}

/// The smallest and largest objects that count, in percent of the
/// picture (a largest of 100: no upper limit).
class TargetSize extends Equatable {
  const TargetSize({
    this.minWidth = 0,
    this.minHeight = 0,
    this.maxWidth = 100,
    this.maxHeight = 100,
  });

  factory TargetSize.fromJson(Json j) => TargetSize(
    minWidth: asInt(j['minWidth']),
    minHeight: asInt(j['minHeight']),
    maxWidth: asInt(j['maxWidth']),
    maxHeight: asInt(j['maxHeight']),
  );

  final int minWidth;
  final int minHeight;
  final int maxWidth;
  final int maxHeight;

  /// No lower and no upper limit.
  bool get any =>
      minWidth == 0 && minHeight == 0 && maxWidth == 100 && maxHeight == 100;

  bool get valid =>
      [
        minWidth,
        minHeight,
        maxWidth,
        maxHeight,
      ].every((v) => v >= 0 && v <= 100) &&
      minWidth <= maxWidth &&
      minHeight <= maxHeight;

  Json toJson() => {
    'minWidth': minWidth,
    'minHeight': minHeight,
    'maxWidth': maxWidth,
    'maxHeight': maxHeight,
  };

  @override
  List<Object?> get props => [minWidth, minHeight, maxWidth, maxHeight];
}

/// A time of day with its own sensitivity, in the camera's local time.
class SensitivityPeriod extends Equatable {
  const SensitivityPeriod({
    required this.enabled,
    required this.start,
    required this.end,
    required this.sensitivity,
  });

  factory SensitivityPeriod.fromJson(Json j) => SensitivityPeriod(
    enabled: j['enabled'] as bool,
    start: j['start'] as String,
    end: j['end'] as String,
    sensitivity: asInt(j['sensitivity']),
  );

  final bool enabled;

  /// `HH:MM`.
  final String start;

  /// `HH:MM` (`23:59` is the end of the day).
  final String end;
  final int sensitivity;

  SensitivityPeriod copyWith({
    bool? enabled,
    String? start,
    String? end,
    int? sensitivity,
  }) => SensitivityPeriod(
    enabled: enabled ?? this.enabled,
    start: start ?? this.start,
    end: end ?? this.end,
    sensitivity: sensitivity ?? this.sensitivity,
  );

  Json toJson() => {
    'enabled': enabled,
    'start': start,
    'end': end,
    'sensitivity': sensitivity,
  };

  @override
  List<Object?> get props => [enabled, start, end, sensitivity];
}

/// One kind of detection (`motion`, `person`, `vehicle`, `pet`).
class DetectionType extends Equatable {
  const DetectionType({
    required this.kind,
    required this.revision,
    this.enabled,
    this.sensitivity,
    this.delay,
    this.zone,
    this.targetSize,
    this.periods = const [],
  });

  factory DetectionType.fromJson(Json j) => DetectionType(
    kind: j['kind'] as String,
    revision: j['revision'] as String,
    enabled: j['enabled'] as bool?,
    sensitivity: j['sensitivity'] == null
        ? null
        : DetectionLevel.fromJson(asJson(j['sensitivity'])),
    delay: j['delay'] == null
        ? null
        : DetectionLevel.fromJson(asJson(j['delay'])),
    zone: j['zone'] == null ? null : DetectionZone.fromJson(asJson(j['zone'])),
    targetSize: j['targetSize'] == null
        ? null
        : TargetSize.fromJson(asJson(j['targetSize'])),
    periods: asJsonList(j['periods']).map(SensitivityPeriod.fromJson).toList(),
  );

  final String kind;
  final String revision;

  /// Null: the camera can't switch it (always on).
  final bool? enabled;

  /// Higher is more sensitive.
  final DetectionLevel? sensitivity;

  /// Seconds something must stay before it counts.
  final DetectionLevel? delay;
  final DetectionZone? zone;
  final TargetSize? targetSize;

  /// Times of day with their own sensitivity (motion).
  final List<SensitivityPeriod> periods;

  /// Off: only its switch shows.
  bool get off => enabled == false;

  Json toJson() => {
    'kind': kind,
    'revision': revision,
    'enabled': ?enabled,
    'sensitivity': ?sensitivity?.toJson(),
    'delay': ?delay?.toJson(),
    'zone': ?zone?.toJson(),
    'targetSize': ?targetSize?.toJson(),
    if (periods.isNotEmpty) 'periods': [for (final p in periods) p.toJson()],
  };

  /// What the camera would show after [patch] (the demo hub's write).
  DetectionType applied(DetectionPatch patch, String revision) => DetectionType(
    kind: kind,
    revision: revision,
    enabled: patch.enabled ?? enabled,
    sensitivity: patch.sensitivity == null
        ? sensitivity
        : sensitivity?.withValue(patch.sensitivity!),
    delay: patch.delay == null ? delay : delay?.withValue(patch.delay!),
    zone: patch.zone == null ? zone : zone?.withCells(patch.zone!),
    targetSize: patch.targetSize ?? targetSize,
    periods: patch.periods ?? periods,
  );

  /// Why the hub would refuse [patch] (its error code), or null.
  String? refuses(DetectionPatch patch) {
    if (patch.revision != revision) return 'setting_changed';
    if (patch.enabled != null && enabled == null) return 'unsupported';
    final s = patch.sensitivity;
    if (s != null) {
      if (sensitivity == null) return 'unsupported';
      if (!sensitivity!.accepts(s)) return 'invalid_request';
    }
    final d = patch.delay;
    if (d != null) {
      if (delay == null) return 'unsupported';
      if (!delay!.accepts(d)) return 'invalid_request';
    }
    final z = patch.zone;
    if (z != null) {
      if (zone == null) return 'unsupported';
      if (!zone!.accepts(z)) return 'invalid_request';
    }
    final t = patch.targetSize;
    if (t != null) {
      if (targetSize == null) return 'unsupported';
      if (!t.valid) return 'invalid_request';
    }
    final p = patch.periods;
    if (p != null) {
      if (periods.isEmpty) return 'unsupported';
      if (p.length != periods.length) return 'invalid_request';
      for (final period in p) {
        if (period.start.compareTo(period.end) >= 0 ||
            !(sensitivity?.accepts(period.sensitivity) ?? false)) {
          return 'invalid_request';
        }
      }
    }
    return null;
  }

  @override
  List<Object?> get props => [
    kind,
    revision,
    enabled,
    sensitivity,
    delay,
    zone,
    targetSize,
    periods,
  ];
}

/// `GET /v1/cameras/{id}/detection`.
class DetectionSettings extends Equatable {
  const DetectionSettings({required this.types});

  factory DetectionSettings.fromJson(Json j) => DetectionSettings(
    types: asJsonList(j['types']).map(DetectionType.fromJson).toList(),
  );

  final List<DetectionType> types;

  DetectionType? type(String kind) =>
      types.where((t) => t.kind == kind).firstOrNull;

  DetectionSettings replacing(DetectionType t) => DetectionSettings(
    types: [
      for (final o in types)
        if (o.kind == t.kind) t else o,
    ],
  );

  Json toJson() => {
    'types': [for (final t in types) t.toJson()],
  };

  @override
  List<Object?> get props => [types];
}

/// `PUT /v1/cameras/{id}/detection`: one kind; what's null stays.
class DetectionPatch extends Equatable {
  const DetectionPatch({
    required this.kind,
    required this.revision,
    this.enabled,
    this.sensitivity,
    this.delay,
    this.zone,
    this.targetSize,
    this.periods,
  });

  factory DetectionPatch.fromJson(Json j) => DetectionPatch(
    kind: j['kind'] as String,
    revision: j['revision'] as String,
    enabled: j['enabled'] as bool?,
    sensitivity: (j['sensitivity'] as num?)?.toInt(),
    delay: (j['delay'] as num?)?.toInt(),
    zone: j['zone'] as String?,
    targetSize: j['targetSize'] == null
        ? null
        : TargetSize.fromJson(asJson(j['targetSize'])),
    periods: j['periods'] == null
        ? null
        : asJsonList(j['periods']).map(SensitivityPeriod.fromJson).toList(),
  );

  final String kind;
  final String revision;
  final bool? enabled;
  final int? sensitivity;
  final int? delay;

  /// The zone's cells, the size the camera reported.
  final String? zone;
  final TargetSize? targetSize;

  /// Every period, in the order read.
  final List<SensitivityPeriod>? periods;

  Json toJson() => {
    'kind': kind,
    'revision': revision,
    'enabled': ?enabled,
    'sensitivity': ?sensitivity,
    'delay': ?delay,
    'zone': ?zone,
    'targetSize': ?targetSize?.toJson(),
    if (periods != null) 'periods': [for (final p in periods!) p.toJson()],
  };

  @override
  List<Object?> get props => [
    kind,
    revision,
    enabled,
    sensitivity,
    delay,
    zone,
    targetSize,
    periods,
  ];
}

/// A rectangle in fractions of the picture (0–1 from the top left).
class MaskArea extends Equatable {
  const MaskArea({
    required this.x,
    required this.y,
    required this.width,
    required this.height,
  });

  factory MaskArea.fromJson(Json j) => MaskArea(
    x: (j['x'] as num).toDouble(),
    y: (j['y'] as num).toDouble(),
    width: (j['width'] as num).toDouble(),
    height: (j['height'] as num).toDouble(),
  );

  final double x;
  final double y;
  final double width;
  final double height;

  bool get valid =>
      [x, y, width, height].every((v) => v.isFinite) &&
      x >= 0 &&
      y >= 0 &&
      width > 0 &&
      height > 0 &&
      x + width <= 1 + 1e-9 &&
      y + height <= 1 + 1e-9;

  MaskArea copyWith({double? x, double? y, double? width, double? height}) =>
      MaskArea(
        x: x ?? this.x,
        y: y ?? this.y,
        width: width ?? this.width,
        height: height ?? this.height,
      );

  Json toJson() => {'x': x, 'y': y, 'width': width, 'height': height};

  @override
  List<Object?> get props => [x, y, width, height];
}

/// `GET /v1/cameras/{id}/privacy-masks`: areas blacked out of the picture.
class PrivacyMasks extends Equatable {
  const PrivacyMasks({
    required this.revision,
    required this.enabled,
    required this.maxAreas,
    this.areas = const [],
  });

  factory PrivacyMasks.fromJson(Json j) => PrivacyMasks(
    revision: j['revision'] as String,
    enabled: j['enabled'] as bool,
    maxAreas: asInt(j['maxAreas']),
    areas: asJsonList(j['areas']).map(MaskArea.fromJson).toList(),
  );

  final String revision;
  final bool enabled;
  final int maxAreas;
  final List<MaskArea> areas;

  Json toJson() => {
    'revision': revision,
    'enabled': enabled,
    'maxAreas': maxAreas,
    'areas': [for (final a in areas) a.toJson()],
  };

  @override
  List<Object?> get props => [revision, enabled, maxAreas, areas];
}

/// `PUT /v1/cameras/{id}/privacy-masks`: the whole list.
class PrivacyMasksPatch extends Equatable {
  const PrivacyMasksPatch({
    required this.revision,
    required this.enabled,
    required this.areas,
  });

  factory PrivacyMasksPatch.fromJson(Json j) => PrivacyMasksPatch(
    revision: j['revision'] as String,
    enabled: j['enabled'] as bool,
    areas: asJsonList(j['areas']).map(MaskArea.fromJson).toList(),
  );

  final String revision;
  final bool enabled;
  final List<MaskArea> areas;

  Json toJson() => {
    'revision': revision,
    'enabled': enabled,
    'areas': [for (final a in areas) a.toJson()],
  };

  @override
  List<Object?> get props => [revision, enabled, areas];
}
