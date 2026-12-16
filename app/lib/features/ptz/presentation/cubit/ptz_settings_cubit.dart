import 'dart:async';

import 'package:camstead/core/api/dto/camera_settings_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum PtzEffect { saved, renamed, deleted, calibrating, changed, failed }

class PtzSettingsState extends Equatable {
  const PtzSettingsState({
    this.loading = true,
    this.camera,
    this.presets,
    this.guard,
    this.patrol,
    this.tracking,
    this.busy = false,
    this.failure,
    this.loadFailure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;

  /// One of the camera's sections didn't load (offline, a timeout): the
  /// page says so, with Retry, rather than that the camera lacks it.
  final AppFailure? loadFailure;
  final Camera? camera;

  /// Null: the camera has none the hub can list, or they didn't load.
  final PtzPresets? presets;
  final PtzGuard? guard;
  final PtzPatrol? patrol;

  /// Auto tracking (the `tracking` settings section), when it has it.
  final bool? tracking;

  /// A write is out: the controls wait for its answer.
  final bool busy;

  /// Why the camera (or the last write) failed.
  final AppFailure? failure;
  final PtzEffect? effect;
  final int effectId;

  PtzCapabilities? get caps => camera?.capabilities.ptz;

  String presetName(int id) =>
      presets?.presets.where((p) => p.id == id).firstOrNull?.name ?? '#$id';

  PtzSettingsState copyWith({
    bool? loading,
    Camera? camera,
    PtzPresets? presets,
    PtzGuard? guard,
    PtzPatrol? patrol,
    bool? tracking,
    bool? busy,
    AppFailure? failure,
    PtzEffect? effect,
    bool bump = false,
  }) => PtzSettingsState(
    loading: loading ?? this.loading,
    camera: camera ?? this.camera,
    presets: presets ?? this.presets,
    guard: guard ?? this.guard,
    patrol: patrol ?? this.patrol,
    tracking: tracking ?? this.tracking,
    busy: busy ?? this.busy,
    failure: failure,
    loadFailure: loadFailure,
    effect: effect,
    effectId: bump ? effectId + 1 : effectId,
  );

  @override
  List<Object?> get props => [
    loading,
    camera,
    presets,
    guard,
    patrol,
    tracking,
    busy,
    failure,
    loadFailure,
    effect,
    effectId,
  ];
}

/// Camera settings → Pan and tilt: the presets (rename, delete), the guard
/// position, the patrol, auto tracking and calibration, as far as the
/// camera has them. Owners and admins change them; a failed write reloads
/// what the camera has instead of being sent again.
class PtzSettingsCubit extends Cubit<PtzSettingsState> {
  PtzSettingsCubit(this.hub, this.cameraId) : super(const PtzSettingsState());

  final HubRepository hub;
  final String cameraId;

  bool get canEdit => hub.role.manages;

  Future<void> load() async {
    emit(state.copyWith(loading: true));
    final cam = await hub.camera(cameraId);
    if (isClosed) return;
    final camera = cam.valueOrNull;
    final caps = camera?.capabilities.ptz;
    if (camera == null || caps == null) {
      emit(
        PtzSettingsState(
          loading: false,
          camera: camera,
          failure: cam.failureOrNull,
          effectId: state.effectId,
        ),
      );
      return;
    }
    final results = await Future.wait<Result<Object?>>([
      if (caps.presets)
        hub.ptzPresets(cameraId)
      else
        Future.value(const Ok(null)),
      if (caps.guard) hub.ptzGuard(cameraId) else Future.value(const Ok(null)),
      if (caps.patrol)
        hub.ptzPatrol(cameraId)
      else
        Future.value(const Ok(null)),
      if (caps.tracking)
        hub.cameraSettings(cameraId, 'tracking')
      else
        Future.value(const Ok(null)),
    ]);
    if (isClosed) return;
    final tracking = results[3].valueOrNull as CameraSettings?;
    emit(
      PtzSettingsState(
        loading: false,
        camera: camera,
        presets: results[0].valueOrNull as PtzPresets?,
        guard: results[1].valueOrNull as PtzGuard?,
        patrol: results[2].valueOrNull as PtzPatrol?,
        tracking: _tracking(tracking),
        // `unsupported` is an answer (presets it can't list), not a failure.
        loadFailure: results
            .map((r) => r.failureOrNull)
            .where((f) => f != null && f.kind != FailureKind.unsupported)
            .firstOrNull,
        effectId: state.effectId,
      ),
    );
  }

  static bool? _tracking(CameraSettings? s) {
    final v = s?.fields.where((f) => f.id == 'autoTracking').firstOrNull?.value;
    return v is bool ? v : null;
  }

  /// Runs one write: busy until it answers; a failure reloads.
  Future<void> _write<T>(
    Future<Result<T>> Function() call,
    PtzSettingsState Function(T value) done,
  ) async {
    if (state.busy || state.loading || !canEdit) return;
    emit(state.copyWith(busy: true));
    final r = await call();
    if (isClosed) return;
    if (r case Ok(:final value)) {
      final next = done(value);
      emit(next.copyWith(busy: false, effect: next.effect, bump: true));
      return;
    }
    final failure = r.failureOrNull!;
    await load();
    if (isClosed) return;
    emit(
      state.copyWith(
        failure: failure,
        effect: failure.code == 'setting_changed'
            ? PtzEffect.changed
            : PtzEffect.failed,
        bump: true,
      ),
    );
  }

  Future<void> renamePreset(int id, String name) => _write(
    () => hub.renamePtzPreset(cameraId, id, name),
    (p) => state.copyWith(
      presets: _withPresets([
        for (final x in state.presets?.presets ?? const <PtzPreset>[])
          if (x.id == id) p else x,
      ]),
      effect: PtzEffect.renamed,
    ),
  );

  Future<void> deletePreset(int id) => _write(
    () => hub.deletePtzPreset(cameraId, id),
    (_) => state.copyWith(
      presets: _withPresets([
        ...?state.presets?.presets.where((x) => x.id != id),
      ]),
      effect: PtzEffect.deleted,
    ),
  );

  PtzPresets _withPresets(List<PtzPreset> list) => PtzPresets(
    presets: list,
    maxPresets: state.presets?.maxPresets ?? 0,
    maxNameLength: state.presets?.maxNameLength ?? 31,
  );

  Future<void> _guard(GuardPatch Function(PtzGuard g) patch) async {
    final g = state.guard;
    if (g == null) return;
    await _write(
      () => hub.setPtzGuard(cameraId, patch(g)),
      (next) => state.copyWith(guard: next, effect: PtzEffect.saved),
    );
  }

  Future<void> setGuardEnabled({required bool on}) =>
      _guard((g) => GuardPatch(revision: g.revision, enabled: on));

  Future<void> setGuardReturn(int seconds) async {
    if (state.guard?.returnAfter.value == seconds) return;
    await _guard((g) => GuardPatch(revision: g.revision, returnAfter: seconds));
  }

  /// Where the camera points now becomes the guard position.
  Future<void> setGuardHere() =>
      _guard((g) => GuardPatch(revision: g.revision, setHere: true));

  /// Turns to the guard position (anyone who can turn the camera).
  Future<void> goToGuard() async {
    final r = await hub.ptz(cameraId, const PtzRequest.guard());
    if (isClosed || r.isOk) return;
    emit(
      state.copyWith(
        failure: r.failureOrNull,
        effect: PtzEffect.failed,
        bump: true,
      ),
    );
  }

  Future<void> _patrol(PatrolPatch Function(PtzPatrol p) patch) async {
    final p = state.patrol;
    if (p == null) return;
    await _write(
      () => hub.setPtzPatrol(cameraId, patch(p)),
      (next) => state.copyWith(patrol: next, effect: PtzEffect.saved),
    );
  }

  Future<void> setPatrolStops(List<PatrolStop> stops) =>
      _patrol((p) => PatrolPatch(revision: p.revision, stops: stops));

  Future<void> setPatrolRunning({required bool on}) =>
      _patrol((p) => PatrolPatch(revision: p.revision, running: on));

  Future<void> setTracking({required bool on}) async {
    final was = state.tracking;
    if (was == null || was == on) return;
    await _write(
      () => hub.setCameraSetting(
        cameraId,
        'tracking',
        SettingPatch(field: 'autoTracking', value: on, expected: was),
      ),
      (s) => state.copyWith(tracking: _tracking(s), effect: PtzEffect.saved),
    );
  }

  Future<void> calibrate() => _write(
    () => hub.calibratePtz(cameraId),
    (_) => state.copyWith(effect: PtzEffect.calibrating),
  );
}
