import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/kept_reads.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum HubSettingsEffect { renamed, deviceRemoved, failed }

class HubSettingsState extends Equatable {
  const HubSettingsState({
    this.loading = true,
    this.hub,
    this.devices = const [],
    this.groups = const [],
    this.failure,
    this.effect,
    this.effectId = 0,
    this.route = HubRoute.lan,
    this.cloud,
    this.relay,
    this.requests = const [],
    this.offline = false,
    this.staleSince,
  });

  final bool loading;
  final HubInfo? hub;
  final List<Device> devices;

  /// For what each person sees (owners and admins).
  final List<Group> groups;

  final AppFailure? failure;
  final HubSettingsEffect? effect;
  final int effectId;

  /// How the phone reached the hub when the screen loaded.
  final HubRoute route;

  /// Owners: how the hub is reached away from home, as set on it.
  final CloudSettings? cloud;

  /// The home's free relay allowance on Camstead cloud, as last heard.
  final RelayStatus? relay;

  /// Owners and admins: phones asking to join (ADR 0107), live.
  final List<PairRequestInfo> requests;

  /// The hub didn't answer the last load (ADR 0120): what shows is this
  /// phone's copy, or nothing when it kept none.
  final bool offline;

  /// When this phone's copy on screen was fresh, while [offline].
  final DateTime? staleSince;

  HubSettingsState copyWith({
    bool? loading,
    HubInfo? hub,
    List<Device>? devices,
    List<Group>? groups,
    AppFailure? failure,
    HubSettingsEffect? effect,
    HubRoute? route,
    CloudSettings? cloud,
    RelayStatus? relay,
    List<PairRequestInfo>? requests,
    bool? offline,
    DateTime? Function()? staleSince,
  }) => HubSettingsState(
    loading: loading ?? this.loading,
    hub: hub ?? this.hub,
    devices: devices ?? this.devices,
    groups: groups ?? this.groups,
    failure: failure ?? this.failure,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
    route: route ?? this.route,
    cloud: cloud ?? this.cloud,
    relay: relay ?? this.relay,
    requests: requests ?? this.requests,
    offline: offline ?? this.offline,
    staleSince: staleSince == null ? this.staleSince : staleSince(),
  );

  @override
  List<Object?> get props => [
    requests,
    offline,
    staleSince,
    loading,
    hub,
    devices,
    groups,
    failure,
    effect,
    effectId,
    route,
    cloud,
    relay,
  ];
}

/// Settings → Hub: name, how the phone reaches it, paired phones, family
/// people.
class HubSettingsCubit extends Cubit<HubSettingsState>
    with ReloadsKeptReads<HubSettingsState> {
  HubSettingsCubit(this._hub, {this.onRenamed})
    : super(const HubSettingsState()) {
    // Kept reads (ADR 0120): the hub's answer when it differs, and the
    // offline line when it stops or starts answering.
    reloadOnRefresh(_hub, load, onStale: true);
    // Requests come and go while People shows (ADR 0107).
    _updates = _hub.updates.listen((u) {
      if (isClosed || !role.manages) return;
      switch (u) {
        case PairRequestArrived(:final request):
          emit(
            state.copyWith(
              requests: [
                for (final r in state.requests)
                  if (r.id != request.id) r,
                request,
              ],
            ),
          );
        case PairRequestClosed(:final requestId):
          emit(
            state.copyWith(
              requests: [
                for (final r in state.requests)
                  if (r.id != requestId) r,
              ],
            ),
          );
        default:
          break;
      }
    });
  }

  final HubRepository _hub;
  late final StreamSubscription<HubUpdate> _updates;

  /// Keeps the locally stored hub name in step.
  final void Function(String hubId, String name)? onRenamed;

  HubRole get role => _hub.role;
  bool get isDemo => _hub.isDemo;

  /// The hub this screen shows (its offline line).
  HubRepository get repository => _hub;

  Future<void> load() async {
    final hubF = _hub.hub();
    final devicesF = _hub.devices();
    // Every role lists the groups it sees (scope labels need them).
    final groupsF = _hub.groups();
    final cloudF = role == HubRole.owner && !isDemo
        ? _hub.cloudSettings()
        : null;
    // Requests aren't kept (ADR 0120): they come after, never holding up
    // what this phone kept.
    final requestsF = role.manages ? _hub.pairRequests() : null;
    final hub = await hubF;
    final devices = await devicesF;
    final groups = (await groupsF).valueOrNull;
    final cloud = (await cloudF)?.valueOrNull;
    if (isClosed) return;
    final failure = hub.failureOrNull ?? devices.failureOrNull;
    final stale = _hub.staleSince;
    emit(
      state.copyWith(
        offline: stale != null || failure?.kind == FailureKind.offline,
        staleSince: () => stale,
        loading: false,
        hub: hub.valueOrNull,
        devices: devices.valueOrNull,
        groups: groups,
        failure: failure,
        route: _hub.route,
        cloud: cloud,
        relay: _hub.relay,
      ),
    );
    final requests = (await requestsF)?.valueOrNull;
    if (isClosed || requests == null) return;
    emit(state.copyWith(requests: requests));
  }

  @override
  Future<void> close() async {
    await _updates.cancel();
    await super.close();
  }

  Future<void> rename(String name) async {
    final trimmed = name.trim();
    if (trimmed.isEmpty || trimmed == state.hub?.name) return;
    final r = await _hub.renameHub(trimmed);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        onRenamed?.call(value.id, value.name);
        emit(state.copyWith(hub: value, effect: HubSettingsEffect.renamed));
      case Err(:final failure):
        emit(
          state.copyWith(failure: failure, effect: HubSettingsEffect.failed),
        );
    }
  }

  Future<void> removeDevice(String id) async {
    final r = await _hub.removeDevice(id);
    if (isClosed) return;
    switch (r) {
      case Ok():
        emit(
          state.copyWith(
            devices: state.devices.where((d) => d.id != id).toList(),
            effect: HubSettingsEffect.deviceRemoved,
          ),
        );
      case Err(:final failure):
        emit(
          state.copyWith(failure: failure, effect: HubSettingsEffect.failed),
        );
    }
  }
}
