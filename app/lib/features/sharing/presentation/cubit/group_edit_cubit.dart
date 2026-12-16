import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum GroupEditEffect { saved, deleted, nameTaken, failed }

class GroupEditState extends Equatable {
  const GroupEditState({
    this.loading = true,
    this.group,
    this.name = '',
    this.cameraIds = const [],
    this.cameras = const [],
    this.saving = false,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;

  /// The group as saved; null for a new one.
  final Group? group;
  final String name;
  final List<String> cameraIds;
  final List<Camera> cameras;
  final bool saving;
  final AppFailure? failure;
  final GroupEditEffect? effect;
  final int effectId;

  GroupEditState copyWith({
    bool? loading,
    Group? group,
    String? name,
    List<String>? cameraIds,
    List<Camera>? cameras,
    bool? saving,
    AppFailure? failure,
    GroupEditEffect? effect,
  }) => GroupEditState(
    loading: loading ?? this.loading,
    group: group ?? this.group,
    name: name ?? this.name,
    cameraIds: cameraIds ?? this.cameraIds,
    cameras: cameras ?? this.cameras,
    saving: saving ?? this.saving,
    failure: failure ?? this.failure,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    loading,
    group,
    name,
    cameraIds,
    cameras,
    saving,
    failure,
    effect,
    effectId,
  ];
}

/// A new group, or an existing one: its name and cameras; delete it.
class GroupEditCubit extends Cubit<GroupEditState> {
  GroupEditCubit(HubRepository hub, {this.groupId})
    : _hub = hub,
      super(const GroupEditState());

  final HubRepository _hub;

  /// Null for a new group.
  final String? groupId;

  static const maxName = 32;

  bool get isNew => groupId == null;

  bool get canSave {
    final name = state.name.trim();
    if (state.loading || state.saving) return false;
    if (name.isEmpty || name.length > maxName) return false;
    final g = state.group;
    if (g == null) return true;
    return name != g.name || !_same(state.cameraIds, g.cameraIds);
  }

  static bool _same(List<String> a, List<String> b) =>
      a.length == b.length && a.toSet().containsAll(b);

  Future<void> load() async {
    final camerasF = _hub.cameras();
    final groupsF = groupId == null ? null : _hub.groups();
    final cameras = await camerasF;
    final groups = await groupsF;
    if (isClosed) return;
    final group = groups?.valueOrNull
        ?.where((g) => g.id == groupId)
        .firstOrNull;
    emit(
      state.copyWith(
        loading: false,
        cameras: cameras.valueOrNull,
        group: group,
        name: group?.name,
        cameraIds: group?.cameraIds,
        failure: cameras.failureOrNull ?? groups?.failureOrNull,
      ),
    );
  }

  void setName(String name) => emit(state.copyWith(name: name));

  void toggleCamera(String id) => emit(
    state.copyWith(
      cameraIds: state.cameraIds.contains(id)
          ? state.cameraIds.where((c) => c != id).toList()
          : [...state.cameraIds, id],
    ),
  );

  Future<void> save() async {
    if (!canSave) return;
    emit(state.copyWith(saving: true));
    final request = GroupRequest(
      name: state.name.trim(),
      // In the order the cameras are listed, not the order they were tapped.
      cameraIds: [
        for (final c in state.cameras)
          if (state.cameraIds.contains(c.id)) c.id,
      ],
    );
    final r = groupId == null
        ? await _hub.createGroup(request)
        : await _hub.updateGroup(groupId!, request);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(
          state.copyWith(
            saving: false,
            group: value,
            name: value.name,
            cameraIds: value.cameraIds,
            effect: GroupEditEffect.saved,
          ),
        );
      case Err(:final failure):
        emit(
          state.copyWith(
            saving: false,
            failure: failure,
            effect: failure.code == 'name_taken'
                ? GroupEditEffect.nameTaken
                : GroupEditEffect.failed,
          ),
        );
    }
  }

  Future<void> delete() async {
    final id = groupId;
    if (id == null || state.saving) return;
    emit(state.copyWith(saving: true));
    final r = await _hub.deleteGroup(id);
    if (isClosed) return;
    switch (r) {
      case Ok():
        emit(state.copyWith(saving: false, effect: GroupEditEffect.deleted));
      case Err(:final failure):
        emit(
          state.copyWith(
            saving: false,
            failure: failure,
            effect: GroupEditEffect.failed,
          ),
        );
    }
  }
}
