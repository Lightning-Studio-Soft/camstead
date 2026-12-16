import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/sharing/domain/access_draft.dart';
import 'package:clock/clock.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum PairRequestsEffect { approved, denied, closed, failed }

class PairRequestsState extends Equatable {
  const PairRequestsState({
    this.loading = true,
    this.requests,
    this.cameras = const [],
    this.groups = const [],
    this.timeZone = 'UTC',
    this.busy,
    this.failure,
    this.effect,
    this.effectId = 0,
    this.effectName,
  });

  final bool loading;

  /// Waiting, oldest first; null until loaded (or when that failed).
  final List<PairRequestInfo>? requests;

  /// For the approve sheet: which cameras, groups and guest hours.
  final List<Camera> cameras;
  final List<Group> groups;
  final String timeZone;

  /// The request being answered.
  final String? busy;
  final AppFailure? failure;
  final PairRequestsEffect? effect;
  final int effectId;

  /// Who the effect is about ("Kid tablet").
  final String? effectName;

  PairRequestsState copyWith({
    bool? loading,
    List<PairRequestInfo>? requests,
    List<Camera>? cameras,
    List<Group>? groups,
    String? timeZone,
    String? busy,
    bool clearBusy = false,
    AppFailure? failure,
    PairRequestsEffect? effect,
    String? effectName,
  }) => PairRequestsState(
    loading: loading ?? this.loading,
    requests: requests ?? this.requests,
    cameras: cameras ?? this.cameras,
    groups: groups ?? this.groups,
    timeZone: timeZone ?? this.timeZone,
    busy: clearBusy ? null : busy ?? this.busy,
    failure: failure ?? this.failure,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
    effectName: effect == null ? this.effectName : effectName,
  );

  @override
  List<Object?> get props => [
    loading,
    requests,
    cameras,
    groups,
    timeZone,
    busy,
    failure,
    effect,
    effectId,
    effectName,
  ];
}

/// Settings → Hub → Requests (ADR 0107): phones that scanned the hub's
/// code and wait. An owner or admin lets one in with what an invite gives
/// (role, cameras, live view and history, guest hours) or says no. The
/// list follows the hub's `pairRequest` and `pairRequestClosed` updates.
class PairRequestsCubit extends Cubit<PairRequestsState> {
  PairRequestsCubit(
    this._hub, {
    required Clock clock,
    Future<String> Function()? timeZone,
  }) : _clock = clock,
       _timeZone = timeZone ?? _utc,
       super(const PairRequestsState()) {
    _updates = _hub.updates.listen(_onUpdate);
  }

  final HubRepository _hub;
  final Clock _clock;
  final Future<String> Function() _timeZone;
  late final StreamSubscription<HubUpdate> _updates;

  static Future<String> _utc() async => 'UTC';

  /// The roles this phone may give.
  List<HubRole> get roles => _hub.role.grantable;

  DateTime get now => _clock.now();

  /// Where a new answer starts: the least a role gives.
  AccessDraft get draft => AccessDraft(
    role: roles.contains(HubRole.viewer)
        ? HubRole.viewer
        : roles.firstOrNull ?? HubRole.viewer,
  );

  Future<void> load() async {
    final requestsF = _hub.pairRequests();
    final camerasF = _hub.cameras();
    final groupsF = _hub.groups();
    final requests = await requestsF;
    final cameras = await camerasF;
    final groups = await groupsF;
    final zone = await _timeZone();
    if (isClosed) return;
    emit(
      state.copyWith(
        loading: false,
        requests: requests.valueOrNull,
        cameras: cameras.valueOrNull,
        groups: groups.valueOrNull,
        timeZone: zone,
        failure: requests.failureOrNull,
      ),
    );
  }

  void _onUpdate(HubUpdate u) {
    final list = state.requests;
    switch (u) {
      case PairRequestArrived(:final request) when list != null:
        emit(
          state.copyWith(
            requests: [
              for (final r in list)
                if (r.id != request.id) r,
              request,
            ],
          ),
        );
      case PairRequestClosed(:final requestId) when list != null:
        _drop(requestId);
      // Back after a drop: what changed meanwhile.
      case Resynced():
        unawaited(load());
      default:
        break;
    }
  }

  void _drop(String id) {
    final list = state.requests;
    if (isClosed || list == null || !list.any((r) => r.id == id)) return;
    emit(state.copyWith(requests: [...list.where((r) => r.id != id)]));
  }

  /// Let [request] in with [draft]'s role, cameras and hours.
  Future<void> approve(PairRequestInfo request, AccessDraft draft) async {
    if (state.busy != null || !roles.contains(draft.role)) return;
    if (draft.problem(now) != null) return;
    emit(state.copyWith(busy: request.id));
    final r = await _hub.approvePairRequest(
      request.id,
      InviteRequest(
        role: draft.role,
        scope: draft.effectiveScope,
        guest: draft.role == HubRole.guest ? draft.guest : null,
        permissions: draft.effectivePermissions,
        // Each camera's own (ADR 0046), for the cameras picked.
        cameraPermissions: draft.cameraPermissionsIn(state.groups),
      ),
    );
    _answered(request, r, PairRequestsEffect.approved);
  }

  /// Say no to [request].
  Future<void> deny(PairRequestInfo request) async {
    if (state.busy != null) return;
    emit(state.copyWith(busy: request.id));
    final r = await _hub.denyPairRequest(request.id);
    _answered(request, r, PairRequestsEffect.denied);
  }

  void _answered(
    PairRequestInfo request,
    Result<Object?> r,
    PairRequestsEffect done,
  ) {
    if (isClosed) return;
    emit(state.copyWith(clearBusy: true));
    switch (r) {
      case Ok():
        _drop(request.id);
        emit(state.copyWith(effect: done, effectName: request.deviceName));
      // Answered elsewhere, cancelled or expired meanwhile.
      case Err(:final failure) when failure.code == 'request_closed':
        _drop(request.id);
        emit(
          state.copyWith(
            effect: PairRequestsEffect.closed,
            effectName: request.deviceName,
          ),
        );
      case Err(:final failure):
        emit(
          state.copyWith(failure: failure, effect: PairRequestsEffect.failed),
        );
    }
  }

  @override
  Future<void> close() async {
    await _updates.cancel();
    await super.close();
  }
}
