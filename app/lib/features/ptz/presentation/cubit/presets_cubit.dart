import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum PresetsEffect { saved, failed }

class PresetsState extends Equatable {
  const PresetsState({
    this.loading = true,
    this.presets,
    this.saving = false,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;

  /// Null: none to list (an external driver's, or they didn't load).
  final PtzPresets? presets;
  final bool saving;
  final AppFailure? failure;
  final PresetsEffect? effect;
  final int effectId;

  PresetsState copyWith({
    bool? loading,
    PtzPresets? presets,
    bool? saving,
    AppFailure? failure,
    PresetsEffect? effect,
    bool bump = false,
  }) => PresetsState(
    loading: loading ?? this.loading,
    presets: presets ?? this.presets,
    saving: saving ?? this.saving,
    failure: failure,
    effect: effect,
    effectId: bump ? effectId + 1 : effectId,
  );

  @override
  List<Object?> get props => [
    loading,
    presets,
    saving,
    failure,
    effect,
    effectId,
  ];
}

/// The live view's presets: one tap goes there (through `LiveCubit`, one
/// PTZ request at a time); owners and admins save the current view as a
/// new one.
class PresetsCubit extends Cubit<PresetsState> {
  PresetsCubit(this.hub, this.cameraId) : super(const PresetsState());

  final HubRepository hub;
  final String cameraId;

  bool get canSave => hub.role.manages;

  Future<void> load() async {
    emit(state.copyWith(loading: true));
    final r = await hub.ptzPresets(cameraId);
    if (isClosed) return;
    emit(
      PresetsState(
        loading: false,
        presets: r.valueOrNull,
        failure: r.failureOrNull,
        effectId: state.effectId,
      ),
    );
  }

  /// Saves where the camera points now as [name].
  Future<void> save(String name) async {
    final current = state.presets;
    if (current == null || state.saving || !canSave) return;
    emit(state.copyWith(saving: true));
    final r = await hub.savePtzPreset(cameraId, name);
    if (isClosed) return;
    if (r case Ok(:final value)) {
      emit(
        state.copyWith(
          saving: false,
          presets: PtzPresets(
            presets: [...current.presets, value]
              ..sort((a, b) => a.id.compareTo(b.id)),
            maxPresets: current.maxPresets,
            maxNameLength: current.maxNameLength,
          ),
          effect: PresetsEffect.saved,
          bump: true,
        ),
      );
      return;
    }
    // It may have been saved anyway: read what the camera has.
    final failure = r.failureOrNull;
    final fresh = await hub.ptzPresets(cameraId);
    if (isClosed) return;
    emit(
      PresetsState(
        loading: false,
        presets: fresh.valueOrNull ?? current,
        failure: failure,
        effect: PresetsEffect.failed,
        effectId: state.effectId + 1,
      ),
    );
  }
}
