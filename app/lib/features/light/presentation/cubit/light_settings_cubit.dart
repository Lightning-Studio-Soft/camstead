import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum LightEffect { saved, changed, failed }

class LightSettingsState extends Equatable {
  const LightSettingsState({
    this.loading = true,
    this.settings,
    this.pending,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;
  final LightSettings? settings;
  final LightSettingsPatch? pending;
  final AppFailure? failure;
  final LightEffect? effect;
  final int effectId;

  bool get saving => pending != null;

  bool get unsupported =>
      settings == null && failure?.kind == FailureKind.unsupported;

  LightSettings? get view {
    final s = settings;
    final p = pending;
    return s == null || p == null ? s : s.applied(p);
  }

  @override
  List<Object?> get props => [
    loading,
    settings,
    pending,
    failure,
    effect,
    effectId,
  ];
}

/// Camera settings → Floodlight: its brightness, when it turns on by
/// itself, for what and for how long. A failed write reloads.
class LightSettingsCubit extends Cubit<LightSettingsState> {
  LightSettingsCubit(this.hub, this.cameraId)
    : super(const LightSettingsState());

  final HubRepository hub;
  final String cameraId;

  bool get canEdit => hub.role.manages;

  Future<void> load() async {
    if (state.saving) return;
    final r = await hub.lightSettings(cameraId);
    if (isClosed) return;
    emit(
      LightSettingsState(
        loading: false,
        settings: r.valueOrNull,
        failure: r.failureOrNull,
        effectId: state.effectId,
      ),
    );
  }

  Future<void> setBrightness(int value) => _save(
    (s) => LightSettingsPatch(revision: s.revision, brightness: value),
    (s) => s.brightness?.value != value,
  );

  Future<void> setMode(LightMode mode) => _save(
    (s) => LightSettingsPatch(revision: s.revision, mode: mode),
    (s) => s.mode != mode && mode != LightMode.other,
  );

  Future<void> setSchedule(LightWindow window) => _save(
    (s) => LightSettingsPatch(revision: s.revision, schedule: window),
    (s) => s.schedule != window && window.start != window.end,
  );

  Future<void> setTrigger(String kind, {required bool on}) => _save(
    (s) => LightSettingsPatch(
      revision: s.revision,
      triggers: [LightTrigger(kind: kind, on: on)],
    ),
    (s) => s.triggers.any((t) => t.kind == kind && t.on != on),
  );

  Future<void> setDuration(int seconds) => _save(
    (s) => LightSettingsPatch(revision: s.revision, duration: seconds),
    (s) => s.duration?.value != seconds,
  );

  Future<void> _save(
    LightSettingsPatch Function(LightSettings s) patchOf,
    bool Function(LightSettings s) changes,
  ) async {
    final s = state.settings;
    if (s == null || state.saving || state.loading || !canEdit) return;
    if (!changes(s)) return;
    final patch = patchOf(s);
    emit(
      LightSettingsState(
        loading: false,
        settings: s,
        pending: patch,
        effectId: state.effectId,
      ),
    );
    final r = await hub.setLightSettings(cameraId, patch);
    if (isClosed) return;
    if (r.valueOrNull case final next?) {
      emit(
        LightSettingsState(
          loading: false,
          settings: next,
          effect: LightEffect.saved,
          effectId: state.effectId + 1,
        ),
      );
      return;
    }
    final failure = r.failureOrNull!;
    final fresh = await hub.lightSettings(cameraId);
    if (isClosed) return;
    emit(
      LightSettingsState(
        loading: false,
        settings: fresh.valueOrNull ?? s,
        failure: failure,
        effect: failure.code == 'setting_changed'
            ? LightEffect.changed
            : LightEffect.failed,
        effectId: state.effectId + 1,
      ),
    );
  }
}
