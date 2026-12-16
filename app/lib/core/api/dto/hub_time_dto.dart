import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// Camera time from the hub (contracts/hub-api.md → "Camera time from the
/// hub"; ADR 0043, 2026-10-17): the hub keeps every camera's time zone,
/// summer time and clock in step with its own zone.

/// How far one camera is from the hub's zone, after the hub's last check.
enum TimeSyncState {
  /// Not checked yet: offline since the hub started, or just added.
  pending,

  /// Zone, summer time and clock right.
  inStep,

  /// The zone doesn't fit the camera's settings: its offset now, summer
  /// time off; the hub writes the next offset when the zone changes.
  nearest,

  /// The hub doesn't know its zone: the clock only.
  noZone,
  failed,

  /// No time settings the hub can write (an NVR's channel, other brands).
  unsupported,

  /// From a newer hub.
  unknown;

  static TimeSyncState parse(Object? v) =>
      values.where((s) => s.name == v && s != unknown).firstOrNull ?? unknown;
}

/// Why a camera only has the zone's offset now (`nearest`).
enum NearestReason {
  /// The camera has no summer time settings.
  noDst,

  /// The zone's summer time moves clocks by a step the camera can't take.
  dstStep,

  /// The zone's offset is past what the camera takes.
  offsetRange,

  /// This year's changes don't fit a month, week and weekday rule.
  irregular,
  unknown;

  static NearestReason? parse(Object? v) => v == null
      ? null
      : values.where((r) => r.name == v && r != unknown).firstOrNull ?? unknown;
}

/// `CameraTime.follows`: the hub keeps this camera in step with its zone.
class ZoneFollow extends Equatable {
  const ZoneFollow({
    required this.timeZone,
    required this.state,
    this.reason,
    String? stateWire,
    String? reasonWire,
  }) : _stateWire = stateWire,
       _reasonWire = reasonWire;

  factory ZoneFollow.fromJson(Json j) => ZoneFollow(
    timeZone: j['timeZone'] as String? ?? '',
    state: TimeSyncState.parse(j['state']),
    reason: NearestReason.parse(j['reason']),
    stateWire: j['state'] as String?,
    reasonWire: j['reason'] as String?,
  );

  final String timeZone;
  final TimeSyncState state;
  final NearestReason? reason;
  final String? _stateWire;
  final String? _reasonWire;

  Json toJson() => {
    'timeZone': timeZone,
    'state': _stateWire ?? state.name,
    'reason': ?(_reasonWire ?? reason?.name),
  };

  @override
  List<Object?> get props => [timeZone, state, reason];
}

/// One camera in `HubTime.cameras`.
class CameraTimeSync extends Equatable {
  const CameraTimeSync({
    required this.cameraId,
    required this.state,
    this.reason,
    this.error,
    this.checkedAt,
    this.changedAt,
    this.nextCheckAt,
    String? stateWire,
    String? reasonWire,
  }) : _stateWire = stateWire,
       _reasonWire = reasonWire;

  factory CameraTimeSync.fromJson(Json j) => CameraTimeSync(
    cameraId: j['cameraId'] as String? ?? '',
    state: TimeSyncState.parse(j['state']),
    reason: NearestReason.parse(j['reason']),
    error: j['error'] as String?,
    checkedAt: parseTimeOrNull(j['checkedAt']),
    changedAt: parseTimeOrNull(j['changedAt']),
    nextCheckAt: parseTimeOrNull(j['nextCheckAt']),
    stateWire: j['state'] as String?,
    reasonWire: j['reason'] as String?,
  );

  final String cameraId;
  final TimeSyncState state;
  final NearestReason? reason;

  /// An API error code (`camera_offline`) when the last check failed.
  final String? error;
  final DateTime? checkedAt;

  /// When the hub last wrote the camera's zone or clock.
  final DateTime? changedAt;
  final DateTime? nextCheckAt;
  final String? _stateWire;
  final String? _reasonWire;

  Json toJson() => {
    'cameraId': cameraId,
    'state': _stateWire ?? state.name,
    'reason': ?(_reasonWire ?? reason?.name),
    'error': ?error,
    'checkedAt': ?formatTimeOrNull(checkedAt),
    'changedAt': ?formatTimeOrNull(changedAt),
    'nextCheckAt': ?formatTimeOrNull(nextCheckAt),
  };

  @override
  List<Object?> get props => [
    cameraId,
    state,
    reason,
    error,
    checkedAt,
    changedAt,
    nextCheckAt,
  ];
}

/// `GET /v1/hub/time`.
class HubTime extends Equatable {
  const HubTime({
    required this.syncCameras,
    this.timeZone,
    this.cameras = const [],
  });

  factory HubTime.fromJson(Json j) => HubTime(
    timeZone: j['timeZone'] as String?,
    syncCameras: j['syncCameras'] as bool? ?? true,
    cameras: asJsonList(j['cameras']).map(CameraTimeSync.fromJson).toList(),
  );

  /// The hub's zone (IANA); null while it doesn't know it.
  final String? timeZone;
  final bool syncCameras;

  /// Empty when [syncCameras] is off.
  final List<CameraTimeSync> cameras;

  CameraTimeSync? camera(String id) =>
      cameras.where((c) => c.cameraId == id).firstOrNull;

  HubTime copyWith({
    String? timeZone,
    bool? syncCameras,
    List<CameraTimeSync>? cameras,
  }) => HubTime(
    timeZone: timeZone ?? this.timeZone,
    syncCameras: syncCameras ?? this.syncCameras,
    cameras: cameras ?? this.cameras,
  );

  Json toJson() => {
    'timeZone': ?timeZone,
    'syncCameras': syncCameras,
    'cameras': cameras.map((c) => c.toJson()).toList(),
  };

  @override
  List<Object?> get props => [timeZone, syncCameras, cameras];
}

/// `PUT /v1/hub/time`: what's left out stays.
class HubTimePatch extends Equatable {
  const HubTimePatch({this.timeZone, this.syncCameras});

  factory HubTimePatch.fromJson(Json j) => HubTimePatch(
    timeZone: j['timeZone'] as String?,
    syncCameras: j['syncCameras'] as bool?,
  );

  final String? timeZone;
  final bool? syncCameras;

  Json toJson() => {'timeZone': ?timeZone, 'syncCameras': ?syncCameras};

  @override
  List<Object?> get props => [timeZone, syncCameras];
}
