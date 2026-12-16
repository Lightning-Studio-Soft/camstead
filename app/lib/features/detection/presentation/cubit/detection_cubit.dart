import 'dart:async';

import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_zones_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum DetectionEffect { saved, changed, failed }

class DetectionState extends Equatable {
  const DetectionState({
    this.loading = true,
    this.settings,
    this.pending,
    this.failure,
    this.camera,
    this.picture,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;
  final DetectionSettings? settings;

  /// The write that's out: the screen shows it until the camera answers.
  final DetectionPatch? pending;

  /// Why the settings couldn't load, or the last write's failure.
  final AppFailure? failure;

  /// For the picture's shape in the zone editor.
  final Camera? camera;

  /// The camera's latest picture, under the zone editor.
  final Uint8List? picture;
  final DetectionEffect? effect;
  final int effectId;

  bool get saving => pending != null;

  /// The camera has no detection settings the hub can change.
  bool get unsupported =>
      settings == null && failure?.kind == FailureKind.unsupported;

  /// [kind] as the screen shows it: with the write that's out.
  DetectionType? view(String kind) {
    final t = settings?.type(kind);
    final p = pending;
    if (t == null || p == null || p.kind != kind) return t;
    return t.applied(p, t.revision);
  }

  /// The picture's width over its height (the sub stream's; 16:9 without one).
  double get aspect {
    final streams = camera?.streams ?? const <StreamInfo>[];
    final sub = streams.where((s) => s.id == 'sub').firstOrNull;
    return (sub ?? streams.firstOrNull)?.aspectRatio ?? 16 / 9;
  }

  DetectionState copyWith({
    bool? loading,
    DetectionSettings? settings,
    Camera? camera,
    Uint8List? picture,
  }) => DetectionState(
    loading: loading ?? this.loading,
    settings: settings ?? this.settings,
    pending: pending,
    failure: failure,
    camera: camera ?? this.camera,
    picture: picture ?? this.picture,
    effectId: effectId,
  );

  @override
  List<Object?> get props => [
    loading,
    settings,
    pending,
    failure,
    camera,
    picture,
    effect,
    effectId,
  ];
}

/// A camera's detection settings: which kinds are on, how sensitive, where
/// in the picture, how big and when. Only the owner writes; each write is
/// checked against a fresh read on the hub, and a failed one reloads what
/// the camera has instead of being sent again.
class DetectionCubit extends Cubit<DetectionState> {
  DetectionCubit(this.hub, this.cameraId, {this.onHub = false})
    : super(const DetectionState());

  final HubRepository hub;
  final String cameraId;

  /// The hub's own motion zone (ADR 0112) instead of the camera's settings:
  /// one `motion` type, its sensitivity 1–10 and its 32 × 18 zone.
  final bool onHub;
  HubZones? _zones;

  /// How the hub watches this camera ([onHub]).
  HubZonesStatus? get hubStatus => _zones?.status;

  /// Tests: the hub zones a page shows without loading them.
  @visibleForTesting
  set seededZones(HubZones z) => _zones = z;

  Future<Result<DetectionSettings>> _read() async {
    if (!onHub) return await hub.detection(cameraId);
    final read = await hub.hubZones(cameraId);
    if (read.valueOrNull case final z?) _zones = z;
    return read.map((z) => z.motionAsDetection());
  }

  Future<Result<DetectionSettings>> _write(DetectionPatch patch) async {
    if (!onHub) return await hub.setDetection(cameraId, patch);
    final zones = _zones;
    if (zones == null) return const Err(AppFailure(FailureKind.unknown));
    final written = await hub.setHubZones(cameraId, zones.motionPatch(patch));
    if (written.valueOrNull case final z?) _zones = z;
    return written.map((z) => z.motionAsDetection());
  }

  bool get canEdit => hub.role == HubRole.owner;

  Future<void> load() async {
    if (state.saving) return;
    emit(state.copyWith(loading: true));
    final results = await Future.wait([
      _read(),
      if (state.camera == null) hub.camera(cameraId),
    ]);
    if (isClosed) return;
    final read = results.first as Result<DetectionSettings>;
    final camera = results.length > 1
        ? (results[1] as Result<Camera>).valueOrNull
        : state.camera;
    emit(
      DetectionState(
        loading: false,
        settings: read.valueOrNull,
        failure: read.failureOrNull,
        camera: camera,
        picture: state.picture,
        effectId: state.effectId,
      ),
    );
    if (state.picture == null && read.isOk && camera != null) {
      unawaited(_loadPicture(camera));
    }
  }

  Future<void> _loadPicture(Camera camera) async {
    if (!camera.capabilities.snapshot || !camera.isOnline) return;
    final picture = await hub.snapshot(cameraId);
    if (isClosed) return;
    if (picture.valueOrNull case final bytes?) {
      emit(state.copyWith(picture: bytes));
    }
  }

  Future<void> setEnabled(String kind, {required bool on}) =>
      _save(kind, (t) => _patch(t, enabled: on), (t) => t.enabled != on);

  Future<void> setSensitivity(String kind, int value) => _save(
    kind,
    (t) => _patch(t, sensitivity: value),
    (t) => t.sensitivity?.value != value,
  );

  Future<void> setDelay(String kind, int value) => _save(
    kind,
    (t) => _patch(t, delay: value),
    (t) => t.delay?.value != value,
  );

  Future<void> setZone(String kind, String cells) =>
      _save(kind, (t) => _patch(t, zone: cells), (t) => t.zone?.cells != cells);

  Future<void> setTargetSize(String kind, TargetSize size) => _save(
    kind,
    (t) => _patch(t, targetSize: size),
    (t) => t.targetSize != size,
  );

  Future<void> setPeriods(String kind, List<SensitivityPeriod> periods) =>
      _save(
        kind,
        (t) => _patch(t, periods: periods),
        (t) => !listEquals(t.periods, periods),
      );

  static DetectionPatch _patch(
    DetectionType t, {
    bool? enabled,
    int? sensitivity,
    int? delay,
    String? zone,
    TargetSize? targetSize,
    List<SensitivityPeriod>? periods,
  }) => DetectionPatch(
    kind: t.kind,
    revision: t.revision,
    enabled: enabled,
    sensitivity: sensitivity,
    delay: delay,
    zone: zone,
    targetSize: targetSize,
    periods: periods,
  );

  Future<void> _save(
    String kind,
    DetectionPatch Function(DetectionType t) patchOf,
    bool Function(DetectionType t) changes,
  ) async {
    final t = state.settings?.type(kind);
    if (t == null || state.saving || state.loading || !canEdit) return;
    if (!changes(t)) return;
    final patch = patchOf(t);
    emit(
      DetectionState(
        loading: false,
        settings: state.settings,
        pending: patch,
        camera: state.camera,
        picture: state.picture,
        effectId: state.effectId,
      ),
    );
    final written = await _write(patch);
    if (isClosed) return;
    if (written.valueOrNull case final settings?) {
      emit(
        DetectionState(
          loading: false,
          settings: settings,
          camera: state.camera,
          picture: state.picture,
          effect: DetectionEffect.saved,
          effectId: state.effectId + 1,
        ),
      );
      return;
    }
    // The write may have reached the camera anyway: read what it has now,
    // never send it again.
    final failure = written.failureOrNull!;
    final fresh = await _read();
    if (isClosed) return;
    emit(
      DetectionState(
        loading: false,
        settings: fresh.valueOrNull ?? state.settings,
        failure: failure,
        camera: state.camera,
        picture: state.picture,
        effect: failure.code == 'setting_changed'
            ? DetectionEffect.changed
            : DetectionEffect.failed,
        effectId: state.effectId + 1,
      ),
    );
  }
}
