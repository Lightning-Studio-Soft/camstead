import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// The hub's own motion zones, sensitivity and privacy zones, on any camera
/// (ADR 0112; `contracts/hub-api.md` "Hub zones"). The camera's own are
/// `DetectionSettings` and `PrivacyMasks`; the pages show these through
/// the same shapes ([HubZones.motionAsDetection], [HubZones.privacyAsMasks]).

/// The motion grid's size.
const hubZoneCols = 32;
const hubZoneRows = 18;

/// How motion zones work on a camera now (`status.motion`).
enum HubMotionBy {
  off,

  /// The camera gives boxes; they're filtered.
  positions,

  /// The hub decodes every frame of the sub stream.
  pixels,

  /// The hub decodes keyframes only.
  keyframes,

  /// The hub can't watch this camera ([HubZonesStatus.reason]).
  unavailable;

  static HubMotionBy fromWire(Object? v) =>
      values.where((m) => m.name == v).firstOrNull ?? unavailable;
}

class HubZonesStatus extends Equatable {
  const HubZonesStatus({required this.motion, this.reason, this.cpuPercent});

  factory HubZonesStatus.fromJson(Json j) => HubZonesStatus(
    motion: HubMotionBy.fromWire(j['motion']),
    reason: j['reason'] as String?,
    cpuPercent: (j['cpuPercent'] as num?)?.toDouble(),
  );

  final HubMotionBy motion;

  /// `h265`, `battery`, `on_demand`, `no_stream`, `no_decoder`.
  final String? reason;

  /// The detector's measured share of one core.
  final double? cpuPercent;

  Json toJson() => {
    'motion': motion.name,
    'reason': ?reason,
    'cpuPercent': ?cpuPercent,
  };

  @override
  List<Object?> get props => [motion, reason, cpuPercent];
}

class HubMotionZone extends Equatable {
  const HubMotionZone({
    required this.enabled,
    required this.sensitivity,
    required this.zone,
  });

  factory HubMotionZone.fromJson(Json j) => HubMotionZone(
    enabled: j['enabled'] as bool,
    sensitivity: asInt(j['sensitivity']),
    zone: DetectionZone.fromJson(asJson(j['zone'])),
  );

  final bool enabled;

  /// 1–10, higher sees smaller changes.
  final int sensitivity;
  final DetectionZone zone;

  Json toJson() => {
    'enabled': enabled,
    'sensitivity': sensitivity,
    'zone': zone.toJson(),
  };

  @override
  List<Object?> get props => [enabled, sensitivity, zone];
}

class HubPrivacyZones extends Equatable {
  const HubPrivacyZones({required this.enabled, this.areas = const []});

  factory HubPrivacyZones.fromJson(Json j) => HubPrivacyZones(
    enabled: j['enabled'] as bool,
    areas: asJsonList(j['areas']).map(MaskArea.fromJson).toList(),
  );

  final bool enabled;
  final List<MaskArea> areas;

  Json toJson() => {
    'enabled': enabled,
    'areas': [for (final a in areas) a.toJson()],
  };

  @override
  List<Object?> get props => [enabled, areas];
}

/// `GET /v1/cameras/{id}/hub-zones`.
class HubZones extends Equatable {
  const HubZones({
    required this.revision,
    required this.motion,
    required this.privacy,
    required this.maxPrivacyZones,
    required this.status,
  });

  factory HubZones.fromJson(Json j) => HubZones(
    revision: j['revision'] as String,
    motion: HubMotionZone.fromJson(asJson(j['motion'])),
    privacy: HubPrivacyZones.fromJson(asJson(j['privacy'])),
    maxPrivacyZones: asInt(j['maxPrivacyZones']),
    status: HubZonesStatus.fromJson(asJson(j['status'])),
  );

  /// A camera never set: motion zones off, every cell on, no privacy zones.
  factory HubZones.initial(String revision) => HubZones(
    revision: revision,
    motion: HubMotionZone(
      enabled: false,
      sensitivity: 5,
      zone: DetectionZone.filled(hubZoneCols, hubZoneRows, on: true),
    ),
    privacy: const HubPrivacyZones(enabled: false),
    maxPrivacyZones: 8,
    status: const HubZonesStatus(motion: HubMotionBy.off),
  );

  final String revision;
  final HubMotionZone motion;
  final HubPrivacyZones privacy;
  final int maxPrivacyZones;
  final HubZonesStatus status;

  /// The motion part in the camera's settings' shape: one `motion` type.
  DetectionSettings motionAsDetection() => DetectionSettings(
    types: [
      DetectionType(
        kind: 'motion',
        revision: revision,
        enabled: motion.enabled,
        sensitivity: DetectionLevel(value: motion.sensitivity, min: 1, max: 10),
        zone: motion.zone,
      ),
    ],
  );

  /// The privacy part in the camera's masks' shape.
  PrivacyMasks privacyAsMasks() => PrivacyMasks(
    revision: revision,
    enabled: privacy.enabled,
    maxAreas: maxPrivacyZones,
    areas: privacy.areas,
  );

  /// A change made on the motion page, as the hub's patch (the motion part
  /// whole).
  HubZonesPatch motionPatch(DetectionPatch p) => HubZonesPatch(
    revision: p.revision,
    motion: HubMotionZone(
      enabled: p.enabled ?? motion.enabled,
      sensitivity: p.sensitivity ?? motion.sensitivity,
      zone: p.zone == null
          ? motion.zone
          : DetectionZone(cols: hubZoneCols, rows: hubZoneRows, cells: p.zone!),
    ),
  );

  /// A save on the privacy page, as the hub's patch.
  HubZonesPatch privacyPatch(PrivacyMasksPatch p) => HubZonesPatch(
    revision: p.revision,
    privacy: HubPrivacyZones(enabled: p.enabled, areas: p.areas),
  );

  HubZones copyWith({
    String? revision,
    HubMotionZone? motion,
    HubPrivacyZones? privacy,
    HubZonesStatus? status,
  }) => HubZones(
    revision: revision ?? this.revision,
    motion: motion ?? this.motion,
    privacy: privacy ?? this.privacy,
    maxPrivacyZones: maxPrivacyZones,
    status: status ?? this.status,
  );

  Json toJson() => {
    'revision': revision,
    'motion': motion.toJson(),
    'privacy': privacy.toJson(),
    'maxPrivacyZones': maxPrivacyZones,
    'status': status.toJson(),
  };

  @override
  List<Object?> get props => [
    revision,
    motion,
    privacy,
    maxPrivacyZones,
    status,
  ];
}

/// `PUT /v1/cameras/{id}/hub-zones`: either part whole, or both.
class HubZonesPatch extends Equatable {
  const HubZonesPatch({required this.revision, this.motion, this.privacy});

  factory HubZonesPatch.fromJson(Json j) => HubZonesPatch(
    revision: j['revision'] as String,
    motion: j['motion'] == null
        ? null
        : HubMotionZone.fromJson(asJson(j['motion'])),
    privacy: j['privacy'] == null
        ? null
        : HubPrivacyZones.fromJson(asJson(j['privacy'])),
  );

  final String revision;
  final HubMotionZone? motion;
  final HubPrivacyZones? privacy;

  Json toJson() => {
    'revision': revision,
    'motion': ?motion?.toJson(),
    'privacy': ?privacy?.toJson(),
  };

  @override
  List<Object?> get props => [revision, motion, privacy];
}

/// Where a detection is (`Position`): 0–10,000 of the picture from its top
/// left. The hub's shape for boxes from any source.
class ZonePosition extends Equatable {
  const ZonePosition({
    required this.kind,
    required this.x,
    required this.y,
    required this.width,
    required this.height,
    this.score,
  });

  factory ZonePosition.fromJson(Json j) => ZonePosition(
    kind: j['kind'] as String,
    x: asInt(j['x']),
    y: asInt(j['y']),
    width: asInt(j['width']),
    height: asInt(j['height']),
    score: (j['score'] as num?)?.toInt(),
  );

  final String kind;
  final int x;
  final int y;
  final int width;
  final int height;
  final int? score;

  Json toJson() => {
    'kind': kind,
    'x': x,
    'y': y,
    'width': width,
    'height': height,
    'score': ?score,
  };

  @override
  List<Object?> get props => [kind, x, y, width, height, score];
}
