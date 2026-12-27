import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/domain/homes_repository.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:camstead/features/sharing/domain/access_draft.dart';
import 'package:clock/clock.dart';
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

/// What the hub with an id can give someone: its cameras, groups, the roles
/// this phone may grant, and the time zone of guest hours.
typedef HomeAccess = ({
  List<Camera> cameras,
  List<Group> groups,
  List<HubRole> roles,
  String timeZone,
});

/// Runs on the paired hub with an id: null when this phone isn't paired
/// with it.
typedef AccessOnHub = Future<HomeAccess?> Function(String hubId);
typedef InviteOnHub = Future<Result<PairingCode>?> Function(
  String hubId,
  InviteRequest request,
);

/// Settings → Account → Requests (contracts/homes.md §3): people asking to
/// join this account's homes (approve on the owner's hub, or deny), and
/// this account's own requests (join once approved). Someone asking to join
/// a whole home (§2a) gets what an invite gives: the hub makes it, and this
/// app seals it to their phone.
class JoinRequestsCubit extends Cubit<JoinRequestsState> {
  JoinRequestsCubit({
    required HomesRepository homes,
    required ApproveOnHub approveOnHub,
    required HubRole? Function(String hubId) roleOn,
    required Future<String?> Function(String sealed, String requestId)
    openInvite,
    required Future<Result<PairedHub>> Function(PairLink link) pair,
    required AccessOnHub accessOn,
    required InviteOnHub inviteOnHub,
    required Clock clock,
  }) : _homes = homes,
       _approveOnHub = approveOnHub,
       _roleOn = roleOn,
       _openInvite = openInvite,
       _pair = pair,
       _accessOn = accessOn,
       _inviteOnHub = inviteOnHub,
       _clock = clock,
       super(const JoinRequestsState());

  final HomesRepository _homes;
  final ApproveOnHub _approveOnHub;
  final HubRole? Function(String hubId) _roleOn;
  final Future<String?> Function(String sealed, String requestId) _openInvite;
  final Future<Result<PairedHub>> Function(PairLink link) _pair;
  final AccessOnHub _accessOn;
  final InviteOnHub _inviteOnHub;
  final Clock _clock;

  /// The invite waits as long as a hub lets it: the asker's phone may be off.
  static const int inviteMinutes = 7 * 24 * 60;

  DateTime get now => _clock.now();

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

  /// What someone may be given on [request]'s home, for the approve sheet.
  /// Null when the hub can't be asked now (an effect says so).
  Future<HomeAccess?> access(IncomingJoinRequest request) async {
    if (state.busy != null) return null;
    emit(state.copyWith(busy: () => request.id));
    final access = await _accessOn(request.hubId);
    if (isClosed) return null;
    if (access == null) {
      _failed(const AppFailure(FailureKind.offline));
    } else {
      emit(state.copyWith(busy: () => null));
    }
    return access;
  }

  /// Lets the asker of a whole home in (§2a) with [draft]'s role, cameras
  /// and hours.
  Future<void> approveHome(
    IncomingJoinRequest request,
    AccessDraft draft, {
    List<Group> groups = const [],
  }) async {
    final key = request.publicKey;
    if (state.busy != null || key == null || draft.problem(now) != null) {
      return;
    }
    emit(state.copyWith(busy: () => request.id));
    final made = await _inviteOnHub(
      request.hubId,
      draft.invite(groups: groups, expiresInMinutes: inviteMinutes),
    );
    if (isClosed) return;
    switch (made) {
      case null:
        _failed(const AppFailure(FailureKind.notFound, code: 'not_paired'));
        return;
      case Err(:final failure):
        _failed(failure);
        return;
      case Ok(:final value):
        final sealed = await PushCipher.sealInvite(value.uri, request.id, key);
        final r = sealed == null
            ? const Err<void>(AppFailure(FailureKind.invalidLink))
            : await _homes.sendJoinInvite(request.id, sealed);
        if (isClosed) return;
        switch (r) {
          case Ok():
            _setIncoming(request.id, JoinState.approved);
          case Err(:final failure):
            _failed(failure);
        }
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
