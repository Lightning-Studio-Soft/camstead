import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/kept_reads.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum CameraManageEffect { renamed, removed, failed }

class CameraManageState extends Equatable {
  const CameraManageState({
    this.loading = true,
    this.cameras = const [],
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;
  final List<Camera> cameras;
  final AppFailure? failure;
  final CameraManageEffect? effect;
  final int effectId;

  CameraManageState copyWith({
    bool? loading,
    List<Camera>? cameras,
    AppFailure? failure,
    CameraManageEffect? effect,
  }) => CameraManageState(
    loading: loading ?? this.loading,
    cameras: cameras ?? this.cameras,
    failure: failure ?? this.failure,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [loading, cameras, failure, effect, effectId];
}

/// Settings → Cameras: rename and remove (owner).
class CameraManageCubit extends Cubit<CameraManageState>
    with ReloadsKeptReads<CameraManageState> {
  CameraManageCubit(HubRepository hub)
    : _hub = hub,
      super(const CameraManageState()) {
    reloadOnRefresh(_hub, load);
  }

  final HubRepository _hub;

  HubRole get role => _hub.role;

  Future<void> load() async {
    final r = await _hub.cameras();
    if (isClosed) return;
    emit(
      state.copyWith(
        loading: false,
        cameras: r.valueOrNull,
        failure: r.failureOrNull,
      ),
    );
  }

  Future<void> rename(String id, String name) async {
    final trimmed = name.trim();
    if (trimmed.isEmpty) return;
    final r = await _hub.renameCamera(id, trimmed);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(
          state.copyWith(
            cameras: [
              for (final c in state.cameras)
                if (c.id == id) value else c,
            ],
            effect: CameraManageEffect.renamed,
          ),
        );
      case Err(:final failure):
        emit(
          state.copyWith(failure: failure, effect: CameraManageEffect.failed),
        );
    }
  }

  Future<void> remove(String id) async {
    final r = await _hub.removeCamera(id);
    if (isClosed) return;
    switch (r) {
      case Ok():
        emit(
          state.copyWith(
            cameras: state.cameras.where((c) => c.id != id).toList(),
            effect: CameraManageEffect.removed,
          ),
        );
      case Err(:final failure):
        emit(
          state.copyWith(failure: failure, effect: CameraManageEffect.failed),
        );
    }
  }
}
