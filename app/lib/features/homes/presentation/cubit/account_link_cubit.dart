import 'dart:async';

import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/homes/domain/homes_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum AccountLinkEffect { linked, unlinked, needsSignIn, failed }

class AccountLinkState extends Equatable {
  const AccountLinkState({
    this.loading = true,
    this.link,
    this.busy = false,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loading;

  /// What the hub says; null until loaded (or when it can't say).
  final AccountLink? link;
  final bool busy;
  final AppFailure? failure;
  final AccountLinkEffect? effect;
  final int effectId;

  bool get linked => link?.linked ?? false;

  AccountLinkState copyWith({
    bool? loading,
    AccountLink? link,
    bool? busy,
    AppFailure? failure,
    AccountLinkEffect? effect,
  }) => AccountLinkState(
    loading: loading ?? this.loading,
    link: link ?? this.link,
    busy: busy ?? this.busy,
    failure: failure ?? this.failure,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [loading, link, busy, failure, effect, effectId];
}

/// Settings → Hub → Account (owner, contracts/homes.md §1): links the hub
/// to the signed-in Camstead account with a ticket from the cloud, so a
/// reinstalled phone can rejoin it from home; or unlinks it.
class AccountLinkCubit extends Cubit<AccountLinkState> {
  AccountLinkCubit({
    required HubRepository hub,
    required HomesRepository homes,
    required Future<bool> Function() signedIn,
  }) : _hub = hub,
       _homes = homes,
       _signedIn = signedIn,
       super(const AccountLinkState());

  final HubRepository _hub;
  final HomesRepository _homes;
  final Future<bool> Function() _signedIn;

  Future<void> load() async {
    final r = await _hub.accountLink();
    if (isClosed) return;
    emit(
      AccountLinkState(
        loading: false,
        link: r.valueOrNull,
        failure: r.failureOrNull,
        effectId: state.effectId,
      ),
    );
  }

  /// Needs a signed-in phone: otherwise asks to sign in first.
  Future<void> link() async {
    if (state.busy) return;
    if (!await _signedIn()) {
      if (!isClosed) {
        emit(state.copyWith(effect: AccountLinkEffect.needsSignIn));
      }
      return;
    }
    if (isClosed) return;
    emit(state.copyWith(busy: true));
    final ticket = await _homes.linkTicket();
    if (isClosed) return;
    final r = switch (ticket) {
      Ok(:final value) => await _hub.linkAccount(value.ticket),
      Err(:final failure) => Err<AccountLink>(failure),
    };
    // A plan bought before the link: the hub asks for it now.
    if (r.isOk) unawaited(_hub.refreshCloudRecording());
    if (isClosed) return;
    emit(
      r.when(
        ok: (link) => state.copyWith(
          busy: false,
          link: link,
          effect: AccountLinkEffect.linked,
        ),
        err: (f) => state.copyWith(
          busy: false,
          failure: f,
          effect: AccountLinkEffect.failed,
        ),
      ),
    );
  }

  Future<void> unlink() async {
    if (state.busy) return;
    emit(state.copyWith(busy: true));
    final r = await _hub.unlinkAccount();
    if (isClosed) return;
    emit(
      r.when(
        ok: (_) => state.copyWith(
          busy: false,
          link: AccountLink(
            linked: false,
            available: state.link?.available ?? true,
          ),
          effect: AccountLinkEffect.unlinked,
        ),
        err: (f) => state.copyWith(
          busy: false,
          failure: f,
          effect: AccountLinkEffect.failed,
        ),
      ),
    );
  }
}
