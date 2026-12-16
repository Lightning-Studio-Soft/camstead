import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum SirenEffect { saved, changed, failed }

class SirenSettingsState extends Equatable {
  const SirenSettingsState({
    this.loading = true,
    this.settings,
    this.pending,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;
  final SirenSettings? settings;

  /// The write that's out: shown until the hub answers.
  final SirenPatch? pending;
  final AppFailure? failure;
  final SirenEffect? effect;
  final int effectId;

  bool get saving => pending != null;

  /// No siren on this camera.
  bool get unsupported =>
      settings == null && failure?.kind == FailureKind.unsupported;

  /// As the screen shows it: with the write that's out.
  SirenSettings? get view {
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

/// Camera settings → Siren: whether the camera sounds it on its alarms,
/// which detections do and when, its volume and how many times it plays.
/// Nothing here sounds it. A failed write reloads, never repeats.
class SirenSettingsCubit extends Cubit<SirenSettingsState> {
  SirenSettingsCubit(this.hub, this.cameraId)
    : super(const SirenSettingsState());

  final HubRepository hub;
  final String cameraId;

  bool get canEdit => hub.role.manages;

  Future<void> load() async {
    if (state.saving) return;
    final r = await hub.sirenSettings(cameraId);
    if (isClosed) return;
    emit(
      SirenSettingsState(
        loading: false,
        settings: r.valueOrNull,
        failure: r.failureOrNull,
        effectId: state.effectId,
      ),
    );
  }

  Future<void> setEnabled({required bool on}) => _save(
    (s) => SirenPatch(revision: s.revision, enabled: on),
    (s) => s.enabled != on,
  );

  Future<void> setVolume(int value) => _save(
    (s) => SirenPatch(revision: s.revision, volume: value),
    (s) => s.volume?.value != value,
  );

  Future<void> setPlays(int value) => _save(
    (s) => SirenPatch(revision: s.revision, plays: value),
    (s) => s.plays.value != value,
  );

  Future<void> setSchedule(String kind, String hours) => _save(
    (s) => SirenPatch(
      revision: s.revision,
      schedule: [SirenSchedule(kind: kind, hours: hours)],
    ),
    (s) => s.scheduleOf(kind)?.hours != hours,
  );

  Future<void> _save(
    SirenPatch Function(SirenSettings s) patchOf,
    bool Function(SirenSettings s) changes,
  ) async {
    final s = state.settings;
    if (s == null || state.saving || state.loading || !canEdit) return;
    if (!changes(s)) return;
    final patch = patchOf(s);
    emit(
      SirenSettingsState(
        loading: false,
        settings: s,
        pending: patch,
        effectId: state.effectId,
      ),
    );
    final r = await hub.setSirenSettings(cameraId, patch);
    if (isClosed) return;
    if (r.valueOrNull case final next?) {
      emit(
        SirenSettingsState(
          loading: false,
          settings: next,
          effect: SirenEffect.saved,
          effectId: state.effectId + 1,
        ),
      );
      return;
    }
    final failure = r.failureOrNull!;
    final fresh = await hub.sirenSettings(cameraId);
    if (isClosed) return;
    emit(
      SirenSettingsState(
        loading: false,
        settings: fresh.valueOrNull ?? s,
        failure: failure,
        effect: failure.code == 'setting_changed'
            ? SirenEffect.changed
            : SirenEffect.failed,
        effectId: state.effectId + 1,
      ),
    );
  }
}
