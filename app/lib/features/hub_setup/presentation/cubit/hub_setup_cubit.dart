import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/hub_setup/data/hub_setup_mail.dart';
import 'package:camstead/features/hub_setup/domain/hub_setup_email.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// What the On a computer page shows once, after a tap.
enum HubSetupEffect {
  /// Camstead emailed the link to the account (toast with [HubSetupState.sentTo]).
  sent,

  /// A mail draft opened in the phone's mail app.
  drafted,

  /// The share sheet opened (no mail app, or Share).
  shared,
  copied,

  /// The account got enough of these emails today (`429`).
  limited,
  failed,
}

class HubSetupState extends Equatable {
  const HubSetupState({
    this.accountEmail,
    this.sending = false,
    this.sentTo,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  /// The signed-in account's address: Email me sends there through
  /// Camstead cloud. Null: Email me opens a mail draft instead.
  final String? accountEmail;
  final bool sending;

  /// The masked address of the last email sent.
  final String? sentTo;
  final AppFailure? failure;
  final HubSetupEffect? effect;
  final int effectId;

  bool get signedIn => accountEmail != null;

  HubSetupState copyWith({
    String? Function()? accountEmail,
    bool? sending,
    String? sentTo,
    AppFailure? failure,
    HubSetupEffect? effect,
  }) => HubSetupState(
    accountEmail: accountEmail == null ? this.accountEmail : accountEmail(),
    sending: sending ?? this.sending,
    sentTo: sentTo ?? this.sentTo,
    failure: failure,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    accountEmail,
    sending,
    sentTo,
    failure,
    effect,
    effectId,
  ];
}

/// Set up a hub → On a computer (ADR 0103): the hub page's link, by email,
/// copied or shared. Signed in, Email me asks Camstead cloud to mail the
/// account's own address; signed out (or an account with no email), it
/// opens a mail draft, and the share sheet when no mail app takes it.
class HubSetupCubit extends Cubit<HubSetupState> {
  HubSetupCubit({
    required HubSetupMail mail,
    required Sharer sharer,
    required HubSetupMessage message,
    required String? Function() accountEmail,
    required Future<bool> Function(Uri uri) openMail,
    required Future<void> Function(String text) copy,
  }) : _mail = mail,
       _sharer = sharer,
       _message = message,
       _accountEmail = accountEmail,
       _openMail = openMail,
       _copy = copy,
       super(HubSetupState(accountEmail: accountEmail()));

  final HubSetupMail _mail;
  final Sharer _sharer;
  final HubSetupMessage _message;
  final String? Function() _accountEmail;
  final Future<bool> Function(Uri) _openMail;
  final Future<void> Function(String) _copy;

  HubSetupMessage get message => _message;

  /// Email me. Never sends twice at once; a lost answer isn't retried (the
  /// email may have gone).
  Future<void> emailMe() async {
    if (state.sending) return;
    final email = _accountEmail();
    if (email == null) {
      // Signed out since the page opened: its line says so now.
      if (state.signedIn) emit(state.copyWith(accountEmail: () => null));
      await _draft();
      return;
    }
    emit(state.copyWith(sending: true, accountEmail: () => email));
    final r = await _mail.emailMe();
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(
          state.copyWith(
            sending: false,
            sentTo: value,
            effect: HubSetupEffect.sent,
          ),
        );
      // An account with no address (contracts/homes.md §8), or a cloud
      // without the route yet: the person sends it themselves.
      case Err(:final failure)
          when failure.code == 'no_email' || failure.status == 404:
        emit(state.copyWith(sending: false));
        await _draft();
      case Err(:final failure) when failure.kind == FailureKind.rateLimited:
        emit(
          state.copyWith(
            sending: false,
            failure: failure,
            effect: HubSetupEffect.limited,
          ),
        );
      case Err(:final failure):
        emit(
          state.copyWith(
            sending: false,
            failure: failure,
            effect: HubSetupEffect.failed,
          ),
        );
    }
  }

  Future<void> _draft() async {
    final opened = await _openMail(_message.mailto);
    if (isClosed) return;
    if (opened) {
      emit(state.copyWith(effect: HubSetupEffect.drafted));
      return;
    }
    await share();
  }

  /// The share sheet with the steps and the link (a mail app gets the
  /// subject too).
  Future<void> share() async {
    await _sharer.shareText(_message.body, subject: _message.subject);
    if (isClosed) return;
    emit(state.copyWith(effect: HubSetupEffect.shared));
  }

  Future<void> copy() async {
    await _copy(_message.link.toString());
    if (isClosed) return;
    emit(state.copyWith(effect: HubSetupEffect.copied));
  }
}
