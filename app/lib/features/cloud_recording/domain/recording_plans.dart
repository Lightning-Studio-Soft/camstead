import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/features/cloud_recording/domain/recording_price.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:equatable/equatable.dart';

/// The account's cloud recording plans (contracts/recording.md → Account):
/// `GET /v1/recording`, and `recording` in `GET /v1/me/entitlements`. The
/// cloud decides every state and price; the app shows them, and prices a
/// draft with the same rules before it's saved.

/// What a camera records and its price, at one moment.
class PlanConfig extends Equatable {
  const PlanConfig({
    required this.streams,
    required this.usage,
    required this.priceCents,
  });

  factory PlanConfig.fromJson(Json j) => PlanConfig(
    streams: asJsonList(j['streams']).map(StreamPlan.fromJson).toList(),
    usage: CameraUsage.fromJson(asJson(j['usage'])),
    priceCents: asInt(j['priceCents']),
  );

  final List<StreamPlan> streams;
  final CameraUsage usage;
  final int priceCents;

  Json toJson() => {
    'streams': streams.map((s) => s.toJson()).toList(),
    'usage': usage.toJson(),
    'priceCents': priceCents,
  };

  @override
  List<Object?> get props => [streams, usage, priceCents];
}

enum CameraPlanState {
  /// Uploading, paid for.
  active,

  /// Asked for, waiting for a tier that covers it.
  pending,

  /// The subscription lapsed or the camera was removed: clips stay until
  /// `deleteAt`.
  ended;

  static CameraPlanState fromWire(Object? v) =>
      values.firstWhere((s) => s.name == v, orElse: () => pending);
}

/// One camera's plan in the account.
class RecordingCamera extends Equatable {
  const RecordingCamera({
    required this.hubId,
    required this.cameraId,
    required this.name,
    required this.state,
    required this.usage,
    this.streams = const [],
    this.priceCents = 0,
    this.pending,
    this.endedAt,
    this.deleteAt,
  });

  factory RecordingCamera.fromJson(Json j) => RecordingCamera(
    hubId: j['hubId'] as String,
    cameraId: j['cameraId'] as String,
    name: j['name'] as String? ?? '',
    state: CameraPlanState.fromWire(j['state']),
    streams: asJsonList(j['streams']).map(StreamPlan.fromJson).toList(),
    usage: CameraUsage.fromJson(asJson(j['usage'])),
    priceCents: asInt(j['priceCents']),
    pending: j['pending'] is Map
        ? PlanConfig.fromJson(asJson(j['pending']))
        : null,
    endedAt: parseTimeOrNull(j['endedAt']),
    deleteAt: parseTimeOrNull(j['deleteAt']),
  );

  final String hubId;
  final String cameraId;
  final String name;
  final CameraPlanState state;

  /// What's recorded now (empty while pending).
  final List<StreamPlan> streams;
  final CameraUsage usage;
  final int priceCents;

  /// A change (or a new plan) waiting for its tier.
  final PlanConfig? pending;
  final DateTime? endedAt;
  final DateTime? deleteAt;

  /// The plan as the account asked for it: the waiting change, or what
  /// records now.
  List<StreamPlan> get askedStreams => pending?.streams ?? streams;

  /// What this camera adds to the account's total (ended cameras with
  /// nothing asked cost nothing).
  int get askedCents =>
      pending?.priceCents ?? (state == CameraPlanState.ended ? 0 : priceCents);

  Json toJson() => {
    'hubId': hubId,
    'cameraId': cameraId,
    'name': name,
    'state': state.name,
    'streams': streams.map((s) => s.toJson()).toList(),
    'usage': usage.toJson(),
    'priceCents': priceCents,
    'pending': pending?.toJson(),
    'endedAt': formatTimeOrNull(endedAt),
    'deleteAt': formatTimeOrNull(deleteAt),
  };

  @override
  List<Object?> get props => [
    hubId,
    cameraId,
    name,
    state,
    streams,
    usage,
    priceCents,
    pending,
    endedAt,
    deleteAt,
  ];
}

/// The account's recording subscription, as the stores report it.
class RecordingSubscription extends Equatable {
  const RecordingSubscription({
    required this.product,
    required this.state,
    this.store,
    this.renews = false,
    this.expiresAt,
  });

  factory RecordingSubscription.fromJson(Json j) => RecordingSubscription(
    product: j['product'] as String,
    state: PlanState.parse(j['state'] as String?),
    store: PlanStore.parse(j['store'] as String?),
    renews: j['renews'] as bool? ?? false,
    expiresAt: parseTimeOrNull(j['expiresAt']),
  );

  /// `recording.tier.<cents>`.
  final String product;
  final PlanState state;
  final PlanStore? store;
  final bool renews;
  final DateTime? expiresAt;

  /// Paid for now (`grace` still counts; `hold`, `expired`, `refunded`
  /// don't).
  bool get isPaid =>
      state == PlanState.active ||
      state == PlanState.trial ||
      state == PlanState.grace;

  /// The tier's cents (0 for a product that isn't one).
  int get budgetCents => tierCents(product) ?? 0;

  Json toJson() => {
    'product': product,
    'state': state.name,
    'store': store?.name,
    'renews': renews,
    'expiresAt': formatTimeOrNull(expiresAt),
  };

  @override
  List<Object?> get props => [product, state, store, renews, expiresAt];
}

/// A camera's place in the bundle.
enum CoveredState {
  active,

  /// The owner left it out.
  off,

  /// Its own per-camera plan records it.
  ownPlan,

  /// The bundle ended; clips readable until `deleteAt`.
  ended;

  static CoveredState parse(String? s) => switch (s) {
    'off' => off,
    'own_plan' => ownPlan,
    'ended' => ended,
    _ => active,
  };

  String get wire => this == ownPlan ? 'own_plan' : name;
}

/// One camera in `recording.covered`.
class CoveredCamera extends Equatable {
  const CoveredCamera({
    required this.hubId,
    required this.cameraId,
    required this.name,
    required this.state,
    this.streams = const [],
    this.deleteAt,
  });

  factory CoveredCamera.fromJson(Json j) => CoveredCamera(
    hubId: j['hubId'] as String,
    cameraId: j['cameraId'] as String,
    name: j['name'] as String? ?? '',
    state: CoveredState.parse(j['state'] as String?),
    streams: asJsonList(j['streams']).map(StreamPlan.fromJson).toList(),
    deleteAt: parseTimeOrNull(j['deleteAt']),
  );

  final String hubId;
  final String cameraId;
  final String name;
  final CoveredState state;
  final List<StreamPlan> streams;
  final DateTime? deleteAt;

  Json toJson() => {
    'hubId': hubId,
    'cameraId': cameraId,
    'name': name,
    'state': state.wire,
    'streams': streams.map((s) => s.toJson()).toList(),
    if (deleteAt != null) 'deleteAt': formatTimeOrNull(deleteAt),
  };

  @override
  List<Object?> get props => [hubId, cameraId, name, state, streams, deleteAt];
}

/// `GET /v1/recording`. An account without plans is `{ "cameras": [] }`.
class RecordingEntitlement extends Equatable {
  const RecordingEntitlement({
    this.cameras = const [],
    this.totalCents = 0,
    this.product,
    this.subscription,
    this.storage,
    this.covered = const [],
  });

  factory RecordingEntitlement.fromJson(Json j) => RecordingEntitlement(
    cameras: asJsonList(j['cameras']).map(RecordingCamera.fromJson).toList(),
    totalCents: asInt(j['totalCents']),
    product: j['product'] as String?,
    subscription: j['subscription'] is Map
        ? RecordingSubscription.fromJson(asJson(j['subscription']))
        : null,
    storage: j['storage'] is Map
        ? StorageUse.fromJson(asJson(j['storage']))
        : null,
    covered: asJsonList(j['covered']).map(CoveredCamera.fromJson).toList(),
  );

  /// A cloud bundle's storage against its cap (ADR 0118); null without one.
  final StorageUse? storage;

  /// The cameras a cloud bundle covers or covered.
  final List<CoveredCamera> covered;

  final List<RecordingCamera> cameras;

  /// The asked plans' prices summed.
  final int totalCents;

  /// The tier [totalCents] needs (null with no plan asked).
  final String? product;
  final RecordingSubscription? subscription;

  RecordingCamera? camera(String hubId, String cameraId) => cameras
      .where((c) => c.hubId == hubId && c.cameraId == cameraId)
      .firstOrNull;

  /// A cloud bundle is paid for now (the cloud leaves `storage` out
  /// without one): no camera needs a plan of its own.
  bool get hasBundle => storage != null;

  CoveredCamera? coveredCamera(String hubId, String cameraId) => covered
      .where((c) => c.hubId == hubId && c.cameraId == cameraId)
      .firstOrNull;

  /// The tier paid for now, if any.
  String? get paidProduct =>
      subscription?.isPaid ?? false ? subscription!.product : null;

  /// The fields Rust leaves out when empty are left out here too.
  Json toJson() => {
    'cameras': cameras.map((c) => c.toJson()).toList(),
    if (totalCents != 0) 'totalCents': totalCents,
    if (product != null) 'product': product,
    if (subscription != null) 'subscription': subscription!.toJson(),
    if (storage != null) 'storage': storage!.toJson(),
    if (covered.isNotEmpty) 'covered': covered.map((c) => c.toJson()).toList(),
  };

  @override
  List<Object?> get props => [
    cameras,
    totalCents,
    product,
    subscription,
    storage,
    covered,
  ];
}

/// `PUT /v1/recording/cameras/{hubId}/{cameraId}`.
class RecordingCameraRequest extends Equatable {
  const RecordingCameraRequest({
    required this.name,
    required this.streams,
    required this.usage,
  });

  factory RecordingCameraRequest.fromJson(Json j) => RecordingCameraRequest(
    name: j['name'] as String,
    streams: asJsonList(j['streams']).map(StreamPlan.fromJson).toList(),
    usage: CameraUsage.fromJson(asJson(j['usage'])),
  );

  final String name;
  final List<StreamPlan> streams;
  final CameraUsage usage;

  Json toJson() => {
    'name': name,
    'streams': streams.map((s) => s.toJson()).toList(),
    'usage': usage.toJson(),
  };

  @override
  List<Object?> get props => [name, streams, usage];
}
