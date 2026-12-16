import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum GroupsEffect { failed }

class GroupsState extends Equatable {
  const GroupsState({
    this.loading = true,
    this.groups = const [],
    this.cameras = const [],
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;

  /// In the owner's order.
  final List<Group> groups;
  final List<Camera> cameras;
  final AppFailure? failure;
  final GroupsEffect? effect;
  final int effectId;

  GroupsState copyWith({
    bool? loading,
    List<Group>? groups,
    List<Camera>? cameras,
    AppFailure? failure,
    GroupsEffect? effect,
  }) => GroupsState(
    loading: loading ?? this.loading,
    groups: groups ?? this.groups,
    cameras: cameras ?? this.cameras,
    failure: failure ?? this.failure,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    loading,
    groups,
    cameras,
    failure,
    effect,
    effectId,
  ];
}

/// Settings → Cameras → Groups: the list, in order (ADR 0009).
class GroupsCubit extends Cubit<GroupsState> {
  GroupsCubit(HubRepository hub) : _hub = hub, super(const GroupsState());

  final HubRepository _hub;

  Future<void> load() async {
    final groupsF = _hub.groups();
    final camerasF = _hub.cameras();
    final groups = await groupsF;
    final cameras = await camerasF;
    if (isClosed) return;
    emit(
      state.copyWith(
        loading: false,
        groups: groups.valueOrNull,
        cameras: cameras.valueOrNull,
        failure: groups.failureOrNull,
      ),
    );
  }

  /// Moves the group at [from] to [to] (its index once moved). The list moves
  /// at once and moves back if the hub refuses.
  Future<void> move(int from, int to) async {
    final before = state.groups;
    if (from < 0 || from >= before.length) return;
    final list = [...before];
    final g = list.removeAt(from);
    list.insert(to.clamp(0, list.length), g);
    emit(state.copyWith(groups: list));
    final r = await _hub.reorderGroups([for (final g in list) g.id]);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(groups: value));
      case Err(:final failure):
        emit(
          state.copyWith(
            groups: before,
            failure: failure,
            effect: GroupsEffect.failed,
          ),
        );
    }
  }
}
