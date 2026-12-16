import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum CameraAiEffect { saved, failed }

class CameraAiState extends Equatable {
  const CameraAiState({
    this.loading = true,
    this.settings,
    this.pending,
    this.cloud = false,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;
  final CameraAi? settings;

  /// What's being saved: shown until the hub answers.
  final CameraAi? pending;

  /// Cloud AI is on in the hub: what it describes can be picked.
  final bool cloud;
  final AppFailure? failure;
  final CameraAiEffect? effect;
  final int effectId;

  bool get saving => pending != null;

  /// A hub from before per-camera AI (2026-12-05): the route isn't there.
  bool get oldHub => settings == null && failure?.kind == FailureKind.notFound;

  /// As the screen shows it: with the switch that's out.
  bool? get on => (pending ?? settings)?.on;

  /// What Cloud AI describes here (ADR 0123); null while it's off for the
  /// home or this camera, and on a hub without the choice.
  AiDescribe? get describe =>
      cloud && (on ?? false) ? (pending ?? settings)?.describe : null;

  @override
  List<Object?> get props => [
    loading,
    settings,
    pending,
    cloud,
    failure,
    effect,
    effectId,
  ];
}

/// Camera settings → Hub AI (ADR 0113): whether the hub's AI looks at this
/// camera. A failed write reloads, never repeats.
class CameraAiCubit extends Cubit<CameraAiState> {
  CameraAiCubit(this.hub, this.cameraId) : super(const CameraAiState());

  final HubRepository hub;
  final String cameraId;

  bool get canEdit => hub.role.manages;

  Future<void> load() async {
    if (state.saving) return;
    final (r, cloud) = await (hub.cameraAi(cameraId), hub.cloudAi()).wait;
    if (isClosed) return;
    emit(
      CameraAiState(
        loading: false,
        settings: r.valueOrNull,
        cloud: cloud.valueOrNull?.on ?? false,
        failure: r.failureOrNull,
        effectId: state.effectId,
      ),
    );
  }

  Future<void> set({required bool on}) async {
    if (state.settings?.on != on) await _save(on: on);
  }

  /// What Cloud AI describes here; only the owner picks it.
  bool get canDescribe => hub.role == HubRole.owner;

  Future<void> setDescribe(AiDescribe describe) async {
    final s = state.settings;
    if (s == null || s.describe == describe || !canDescribe) return;
    await _save(on: s.on, describe: describe);
  }

  Future<void> _save({required bool on, AiDescribe? describe}) async {
    final s = state.settings;
    if (s == null || state.saving || state.loading || !canEdit) return;
    final cloud = state.cloud;
    emit(
      CameraAiState(
        loading: false,
        settings: s,
        pending: CameraAi(on: on, describe: describe ?? s.describe),
        cloud: cloud,
        effectId: state.effectId,
      ),
    );
    final r = await hub.setCameraAi(cameraId, on: on, describe: describe);
    if (isClosed) return;
    if (r.valueOrNull case final next?) {
      emit(
        CameraAiState(
          loading: false,
          settings: next,
          cloud: cloud,
          effect: CameraAiEffect.saved,
          effectId: state.effectId + 1,
        ),
      );
      return;
    }
    final fresh = await hub.cameraAi(cameraId);
    if (isClosed) return;
    emit(
      CameraAiState(
        loading: false,
        settings: fresh.valueOrNull ?? s,
        cloud: cloud,
        failure: r.failureOrNull,
        effect: CameraAiEffect.failed,
        effectId: state.effectId + 1,
      ),
    );
  }
}
