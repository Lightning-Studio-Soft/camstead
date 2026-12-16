import 'package:camstead/core/api/dto/camera_settings_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

class CameraControlsState extends Equatable {
  const CameraControlsState({
    this.loading = true,
    this.saving = false,
    this.settings,
    this.failure,
    this.effectId = 0,
  });
  final bool loading;
  final bool saving;
  final CameraSettings? settings;
  final AppFailure? failure;
  final int effectId;
  @override
  List<Object?> get props => [loading, saving, settings, failure, effectId];
}

class CameraControlsCubit extends Cubit<CameraControlsState> {
  CameraControlsCubit(this.hub, this.cameraId, this.section)
    : super(const CameraControlsState());
  final HubRepository hub;
  final String cameraId;
  final String section;
  Future<void> load() async {
    if (state.saving) return;
    emit(
      CameraControlsState(settings: state.settings, effectId: state.effectId),
    );
    final result = await hub.cameraSettings(cameraId, section);
    if (isClosed) return;
    emit(
      CameraControlsState(
        loading: false,
        settings: result.valueOrNull,
        failure: result.failureOrNull,
        effectId: state.effectId,
      ),
    );
  }

  Future<void> save(CameraSetting field, Object? value) async {
    if (state.saving || state.loading || value == field.value) return;
    if (!field.accepts(value)) {
      emit(
        CameraControlsState(
          loading: false,
          settings: state.settings,
          failure: const AppFailure(FailureKind.invalidRequest),
          effectId: state.effectId + 1,
        ),
      );
      return;
    }
    emit(
      CameraControlsState(
        loading: false,
        saving: true,
        settings: state.settings,
        effectId: state.effectId,
      ),
    );
    final result = await hub.setCameraSetting(
      cameraId,
      section,
      SettingPatch(field: field.id, value: value, expected: field.value),
    );
    if (isClosed) return;
    // Always reload after a lost/rejected response. A mutation may have reached
    // the camera; never replay it or leave the form showing a guessed value.
    final actual = result.isOk
        ? result
        : await hub.cameraSettings(cameraId, section);
    if (isClosed) return;
    emit(
      CameraControlsState(
        loading: false,
        settings: actual.valueOrNull,
        failure: result.failureOrNull ?? actual.failureOrNull,
        effectId: state.effectId + 1,
      ),
    );
  }
}
