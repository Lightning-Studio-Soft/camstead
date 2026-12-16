import 'package:camstead/core/api/dto/sound_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum SoundAlertsEffect { saved, failed }

class SoundAlertsState extends Equatable {
  const SoundAlertsState({
    this.loading = true,
    this.settings,
    this.pending,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;
  final SoundDetection? settings;

  /// The write that's out: shown until the hub answers.
  final SoundDetectionPatch? pending;
  final AppFailure? failure;
  final SoundAlertsEffect? effect;
  final int effectId;

  bool get saving => pending != null;

  /// A hub from before sound alerts (ADR 0117): the route isn't there.
  bool get oldHub => settings == null && failure?.kind == FailureKind.notFound;

  /// As the screen shows it: with the write that's out.
  SoundDetection? get view {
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

/// Camera settings → Sound alerts (ADR 0117): loud sounds and crying the
/// hub hears in the camera's sound, and how sensitive. A failed write
/// reloads, never repeats.
class SoundAlertsCubit extends Cubit<SoundAlertsState> {
  SoundAlertsCubit(this.hub, this.cameraId) : super(const SoundAlertsState());

  final HubRepository hub;
  final String cameraId;

  bool get canEdit => hub.role.manages;

  Future<void> load() async {
    if (state.saving) return;
    final r = await hub.soundDetection(cameraId);
    if (isClosed) return;
    emit(
      SoundAlertsState(
        loading: false,
        settings: r.valueOrNull,
        failure: r.failureOrNull,
        effectId: state.effectId,
      ),
    );
  }

  Future<void> setLoud({required bool on}) =>
      _save(SoundDetectionPatch(loud: on), (s) => s.loud != on);

  Future<void> setCry({required bool on}) =>
      _save(SoundDetectionPatch(cry: on), (s) => s.cry != on);

  Future<void> setSensitivity(int value) => _save(
    SoundDetectionPatch(sensitivity: value),
    (s) => s.sensitivity != value,
  );

  Future<void> _save(
    SoundDetectionPatch patch,
    bool Function(SoundDetection s) changes,
  ) async {
    final s = state.settings;
    if (s == null || state.saving || state.loading || !canEdit) return;
    if (!changes(s)) return;
    emit(
      SoundAlertsState(
        loading: false,
        settings: s,
        pending: patch,
        effectId: state.effectId,
      ),
    );
    final r = await hub.setSoundDetection(cameraId, patch);
    if (isClosed) return;
    if (r.valueOrNull case final next?) {
      emit(
        SoundAlertsState(
          loading: false,
          settings: next,
          effect: SoundAlertsEffect.saved,
          effectId: state.effectId + 1,
        ),
      );
      return;
    }
    final fresh = await hub.soundDetection(cameraId);
    if (isClosed) return;
    emit(
      SoundAlertsState(
        loading: false,
        settings: fresh.valueOrNull ?? s,
        failure: r.failureOrNull,
        effect: SoundAlertsEffect.failed,
        effectId: state.effectId + 1,
      ),
    );
  }
}
