import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/domain/homes_repository.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum JoinEffect { approved, denied, joined, failed }

class JoinRequestsState extends Equatable {
  const JoinRequestsState({
    this.loading = true,
    this.requests,
    this.failure,
    this.busy,
    this.effect,
    this.effectId = 0,
    this.effectFailure,
  });

  final bool loading;

  /// Null until loaded.
  final JoinRequests? requests;
  final AppFailure? failure;

  /// The request being answered or joined.
  final String? busy;
  final JoinEffect? effect;
  final int effectId;
  final AppFailure? effectFailure;

  JoinRequestsState copyWith({
    bool? loading,
    JoinRequests? requests,
    AppFailure? Function()? failure,
    String? Function()? busy,
    JoinEffect? effect,
    AppFailure? effectFailure,
  }) => JoinRequestsState(
    loading: loading ?? this.loading,
    requests: requests ?? this.requests,
    failure: failure == null ? this.failure : failure(),
    busy: busy == null ? this.busy : busy(),
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
    effectFailure: effectFailure,
  );

  @override
  List<Object?> get props => [
    loading,
    requests,
    failure,
    busy,
    effect,
    effectId,
    effectFailure,
  ];
}

/// Approves a request on the paired hub with [hubId]: null when this phone
/// isn't paired with it.
typedef ApproveOnHub = Future<Result<void>?> Function(
  String hubId,
  String requestId,
  JoinApproval approval,
);

/// Settings → Account → Requests (contracts/homes.md §3): people asking to
/// join this account's homes (approve on the owner's hub, or deny), and
/// this account's own requests (join once approved).
class JoinRequestsCubit extends Cubit<JoinRequestsState> {
  JoinRequestsCubit({
    required HomesRepository homes,
    required ApproveOnHub approveOnHub,
    required HubRole? Function(String hubId) roleOn,
    required Future<String?> Function(String sealed, String requestId)
    openInvite,
    required Future<Result<PairedHub>> Function(PairLink link) pair,
  }) : _homes = homes,
       _approveOnHub = approveOnHub,
       _roleOn = roleOn,
       _openInvite = openInvite,
       _pair = pair,
       super(const JoinRequestsState());

  final HomesRepository _homes;
  final ApproveOnHub _approveOnHub;
  final HubRole? Function(String hubId) _roleOn;
  final Future<String?> Function(String sealed, String requestId) _openInvite;
  final Future<Result<PairedHub>> Function(PairLink link) _pair;

  /// Whether this phone can approve on [hubId]: paired there as an owner
  /// or admin.
  bool canApprove(String hubId) => _roleOn(hubId)?.manages ?? false;

  Future<void> load() async {
    final r = await _homes.joinRequests();
    if (isClosed) return;
    emit(
      state.copyWith(
        loading: false,
        requests: r.valueOrNull,
        failure: () => r.failureOrNull,
      ),
    );
  }

  void _setIncoming(String id, JoinState next) {
    final r = state.requests;
    if (r == null) return;
    emit(
      state.copyWith(
        busy: () => null,
        requests: JoinRequests(
          incoming: [
            for (final i in r.incoming)
              if (i.id == id) i.withState(next) else i,
          ],
          outgoing: r.outgoing,
        ),
        effect: next == JoinState.approved
            ? JoinEffect.approved
            : JoinEffect.denied,
      ),
    );
  }

  void _failed(AppFailure f) => emit(
    state.copyWith(
      busy: () => null,
      effect: JoinEffect.failed,
      effectFailure: f,
    ),
  );

  Future<void> approve(
    IncomingJoinRequest request, {
    HubRole role = HubRole.viewer,
  }) async {
    if (state.busy != null) return;
    emit(state.copyWith(busy: () => request.id));
    final r = await _approveOnHub(
      request.hubId,
      request.id,
      JoinApproval(role: role),
    );
    if (isClosed) return;
    switch (r) {
      case null:
        _failed(const AppFailure(FailureKind.notFound, code: 'not_paired'));
      case Ok():
        _setIncoming(request.id, JoinState.approved);
      case Err(:final failure):
        _failed(failure);
    }
  }

  Future<void> deny(IncomingJoinRequest request) async {
    if (state.busy != null) return;
    emit(state.copyWith(busy: () => request.id));
    final r = await _homes.denyJoin(request.id);
    if (isClosed) return;
    switch (r) {
      case Ok():
        _setIncoming(request.id, JoinState.denied);
      case Err(:final failure):
        _failed(failure);
    }
  }

  /// Opens the approved request's invite and pairs with it, then removes
  /// the request.
  Future<void> join(OutgoingJoinRequest request) async {
    final sealed = request.invite;
    if (state.busy != null || sealed == null) return;
    emit(state.copyWith(busy: () => request.id));
    final uri = await _openInvite(sealed, request.id);
    final link = uri == null ? null : PairLink.tryParse(uri);
    if (isClosed) return;
    if (link == null) {
      _failed(const AppFailure(FailureKind.invalidLink));
      return;
    }
    final r = await _pair(link);
    if (isClosed) return;
    switch (r) {
      case Ok():
        await _homes.deleteJoin(request.id);
        if (isClosed) return;
        final all = state.requests;
        emit(
          state.copyWith(
            busy: () => null,
            requests: all == null
                ? null
                : JoinRequests(
                    incoming: all.incoming,
                    outgoing: [
                      for (final o in all.outgoing)
                        if (o.id != request.id) o,
                    ],
                  ),
            effect: JoinEffect.joined,
          ),
        );
      case Err(:final failure):
        _failed(failure);
    }
  }
}
