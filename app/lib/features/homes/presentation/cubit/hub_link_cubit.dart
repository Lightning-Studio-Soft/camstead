import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/features/homes/domain/homes_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Whether the hub is the signed-in account's, which every cloud plan needs
/// (cloud recording, Cloud AI), and if not, why.
enum HubLinkStatus {
  checking,

  /// Linked to this account: plans cover its cameras.
  owned,

  /// Nobody's yet: Link.
  notLinked,

  /// Another account's ([HubLinkState.linkedEmail]): Move.
  otherAccount,

  /// This device isn't the hub's owner, who is the only one to link it.
  notHubOwner,

  /// No account on this device.
  signedOut,

  /// The hub runs without the cloud (`--no-cloud`).
  hubNoCloud,

  /// Camstead cloud didn't answer.
  cloudOffline,

  /// The hub didn't answer.
  hubOffline;

  /// The person can end it here, with [HubLinkCubit.link].
  bool get canLink => this == notLinked || this == otherAccount;
}

class HubLinkState extends Equatable {
  const HubLinkState({
    this.status = HubLinkStatus.checking,
    this.email,
    this.linkedEmail,
    this.phoneOnly = false,
    this.busy = false,
    this.failure,
  });

  final HubLinkStatus status;

  /// The signed-in account, the one a link is for.
  final String? email;

  /// Whose the hub is now, masked by the hub (`s***@example.com`).
  final String? linkedEmail;

  /// The hub runs inside the app: the words say "this phone".
  final bool phoneOnly;
  final bool busy;

  /// Why the last [HubLinkCubit.link] failed.
  final AppFailure? failure;

  bool get owned => status == HubLinkStatus.owned;

  @override
  List<Object?> get props => [
    status,
    email,
    linkedEmail,
    phoneOnly,
    busy,
    failure,
  ];
}

/// Asks whose the hub is, and links it to the signed-in account when the
/// person says so (contracts/homes.md §1). The cloud's word counts: the hub
/// is this account's when `GET /v1/me/homes` lists it as its owner's.
class HubLinkCubit extends Cubit<HubLinkState> {
  HubLinkCubit({
    required HubRepository hub,
    required HomesRepository homes,
    required Future<Account?> Function() account,
    bool phoneOnly = false,
  }) : _hub = hub,
       _homes = homes,
       _account = account,
       super(HubLinkState(phoneOnly: phoneOnly));

  final HubRepository _hub;
  final HomesRepository _homes;
  final Future<Account?> Function() _account;

  Future<void> check() async {
    final account = await _account();
    if (isClosed) return;
    if (account == null) {
      _show(HubLinkStatus.signedOut);
      return;
    }
    final homes = await _homes.homes();
    if (isClosed) return;
    switch (homes) {
      case Err(:final failure):
        _show(
          failure.kind == FailureKind.unauthorized
              ? HubLinkStatus.signedOut
              : HubLinkStatus.cloudOffline,
          email: account.email,
        );
        return;
      case Ok(:final value)
          when value.any((h) => h.owner && h.hubId == _hub.hubId):
        _show(HubLinkStatus.owned, email: account.email);
        return;
      case Ok():
        break;
    }
    if (_hub.role != HubRole.owner) {
      _show(HubLinkStatus.notHubOwner, email: account.email);
      return;
    }
    final link = await _hub.accountLink();
    if (isClosed) return;
    switch (link) {
      case Err(:final failure):
        _show(
          failure.kind == FailureKind.forbidden
              ? HubLinkStatus.notHubOwner
              : HubLinkStatus.hubOffline,
          email: account.email,
        );
      case Ok(:final value):
        _show(
          !value.available
              ? HubLinkStatus.hubNoCloud
              : value.linked
              ? HubLinkStatus.otherAccount
              : HubLinkStatus.notLinked,
          email: account.email,
          linkedEmail: value.linked ? value.email : null,
        );
    }
  }

  void _show(HubLinkStatus status, {String? email, String? linkedEmail}) =>
      emit(
        HubLinkState(
          status: status,
          email: email,
          linkedEmail: linkedEmail,
          phoneOnly: state.phoneOnly,
        ),
      );

  /// Retry: shows the check going on.
  Future<void> retry() async {
    _show(HubLinkStatus.checking, email: state.email);
    await check();
  }

  /// Links the hub to the signed-in account (the person just agreed to it).
  /// From another account it moves.
  Future<void> link() async {
    final s = state;
    if (s.busy || !s.status.canLink) return;
    HubLinkState now({
      HubLinkStatus? status,
      bool busy = false,
      AppFailure? failure,
    }) => HubLinkState(
      status: status ?? s.status,
      email: s.email,
      linkedEmail: s.linkedEmail,
      phoneOnly: s.phoneOnly,
      busy: busy,
      failure: failure,
    );
    emit(now(busy: true));
    final ticket = await _homes.linkTicket();
    if (isClosed) return;
    final failure = switch (ticket) {
      Ok(:final value) => (await _hub.linkAccount(value.ticket)).failureOrNull,
      Err(:final failure) => failure,
    };
    if (isClosed) return;
    if (failure != null) {
      emit(
        failure.kind == FailureKind.forbidden
            ? now(status: HubLinkStatus.notHubOwner)
            : now(failure: failure),
      );
      return;
    }
    // The hub asks for its cameras' plans now, not at its next turn.
    await _hub.refreshCloudRecording();
    if (!isClosed) emit(now(status: HubLinkStatus.owned));
  }
}
