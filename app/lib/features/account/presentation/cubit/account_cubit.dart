import 'dart:async';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:camstead/features/account/presentation/cubit/terms_cubit.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

class AccountState extends Equatable {
  const AccountState({
    this.loaded = false,
    this.account,
    this.appleAvailable = false,
    this.googleAvailable = false,
    this.browser = false,
    this.busy,
    this.devices,
    this.devicesFailed = false,
    this.deleting = false,
    this.sessionEnded = false,
  });

  final bool loaded;
  final Account? account;
  final bool appleAvailable;
  final bool googleAvailable;

  /// Apple and Google sign in on the cloud's page in the browser here (a
  /// computer, ADR 0111).
  final bool browser;

  /// The sign-in in progress (its button shows a spinner).
  final SignInProvider? busy;

  /// Apple or Google waits in the browser: "Finish in your browser".
  bool get waitingInBrowser =>
      browser &&
      (busy == SignInProvider.apple || busy == SignInProvider.google);

  /// Phones signed in to the account; null until loaded.
  final List<AccountDevice>? devices;
  final bool devicesFailed;
  final bool deleting;

  /// The cloud ended this phone's session (signed out elsewhere).
  final bool sessionEnded;

  bool get signedIn => account != null;

  AccountState copyWith({
    bool? loaded,
    Account? Function()? account,
    bool? appleAvailable,
    bool? googleAvailable,
    bool? browser,
    SignInProvider? Function()? busy,
    List<AccountDevice>? Function()? devices,
    bool? devicesFailed,
    bool? deleting,
    bool? sessionEnded,
  }) => AccountState(
    loaded: loaded ?? this.loaded,
    account: account == null ? this.account : account(),
    appleAvailable: appleAvailable ?? this.appleAvailable,
    googleAvailable: googleAvailable ?? this.googleAvailable,
    browser: browser ?? this.browser,
    busy: busy == null ? this.busy : busy(),
    devices: devices == null ? this.devices : devices(),
    devicesFailed: devicesFailed ?? this.devicesFailed,
    deleting: deleting ?? this.deleting,
    sessionEnded: sessionEnded ?? this.sessionEnded,
  );

  @override
  List<Object?> get props => [
    loaded,
    account,
    appleAvailable,
    googleAvailable,
    browser,
    busy,
    devices,
    devicesFailed,
    deleting,
    sessionEnded,
  ];
}

/// Settings → Account: who is signed in, signing in and out, this account's
/// phones, and deleting the account (App Review 5.1.1(v)).
class AccountCubit extends Cubit<AccountState> {
  AccountCubit({required AccountRepository repository, TermsCubit? terms})
    : _repo = repository,
      _terms = terms,
      super(const AccountState()) {
    _revoked = _repo.revoked.listen((_) {
      if (!isClosed) {
        emit(
          state.copyWith(
            account: () => null,
            devices: () => null,
            sessionEnded: true,
          ),
        );
        _terms?.signedOut();
      }
    });
  }

  final AccountRepository _repo;

  /// The sign-in buttons sit under the terms line: a sign-in records the
  /// agreement for the account.
  final TermsCubit? _terms;
  late final StreamSubscription<void> _revoked;

  /// Reads the stored account and which sign-ins this device offers.
  Future<void> load() async {
    final account = await _repo.load();
    final (apple, google) = await _providers();
    if (isClosed) return;
    emit(
      state.copyWith(
        loaded: true,
        account: () => account,
        appleAvailable: apple,
        googleAvailable: google,
        browser: _repo.browserSignIn,
      ),
    );
  }

  Future<(bool, bool)> _providers() =>
      (_repo.appleAvailable(), _repo.googleAvailable()).wait;

  /// Asks again which sign-ins there are (a computer that was offline
  /// when the app started gets Apple and Google once the cloud answers).
  Future<void> _reloadProviders() async {
    final (apple, google) = await _providers();
    if (isClosed || state.signedIn) return;
    emit(state.copyWith(appleAvailable: apple, googleAvailable: google));
  }

  Future<SignInOutcome> signInWithApple() =>
      _signIn(SignInProvider.apple, _repo.signInWithApple);

  Future<SignInOutcome> signInWithGoogle() =>
      _signIn(SignInProvider.google, _repo.signInWithGoogle);

  /// Stops Apple or Google waiting in the browser ("Finish in your
  /// browser" → Cancel): the sign-in ends cancelled.
  void cancelSignIn() => _repo.cancelSignIn();

  Future<SignInOutcome> _signIn(
    SignInProvider provider,
    Future<SignInOutcome> Function() run,
  ) async {
    if (state.busy != null) return const SignInCancelled();
    emit(state.copyWith(busy: () => provider));
    final out = await run();
    if (isClosed) return out;
    if (out is SignedIn) {
      emit(_signedIn(out.account).copyWith(busy: () => null));
      await _terms?.signedIn(out.account);
      await _loadDevices();
    } else {
      emit(state.copyWith(busy: () => null));
    }
    return out;
  }

  /// After the email code flow (or any sign-in) succeeded: shows the account
  /// and loads its phones.
  Future<void> signedIn(Account account) async {
    emit(_signedIn(account));
    await _terms?.signedIn(account);
    await _loadDevices();
  }

  AccountState _signedIn(Account account) => state.copyWith(
    account: () => account,
    devices: () => null,
    devicesFailed: false,
    sessionEnded: false,
  );

  /// Refreshes the profile and the list of phones (the account screen);
  /// signed out, which sign-ins there are.
  Future<void> refresh() async {
    if (!state.signedIn) {
      if (state.loaded && state.browser) await _reloadProviders();
      return;
    }
    final results = await (_repo.refreshAccount(), _repo.devices()).wait;
    if (isClosed || !state.signedIn) return;
    final (account, devices) = results;
    emit(
      state.copyWith(
        account: () => account.valueOrNull ?? state.account,
        devices: () => devices.valueOrNull ?? state.devices,
        devicesFailed: !devices.isOk,
      ),
    );
  }

  Future<void> _loadDevices() async {
    final devices = await _repo.devices();
    if (isClosed || !state.signedIn) return;
    emit(
      state.copyWith(
        devices: () => devices.valueOrNull ?? state.devices,
        devicesFailed: !devices.isOk,
      ),
    );
  }

  Future<Result<void>> signOutDevice(String id) async {
    final r = await _repo.signOutDevice(id);
    if (r.isOk && !isClosed) {
      emit(
        state.copyWith(
          devices: () => [
            for (final d in state.devices ?? const <AccountDevice>[])
              if (d.id != id) d,
          ],
        ),
      );
    }
    return r;
  }

  Future<void> signOut() async {
    await _repo.signOut();
    _terms?.signedOut();
    if (!isClosed) {
      emit(state.copyWith(account: () => null, devices: () => null));
    }
  }

  Future<Result<void>> deleteAccount() async {
    emit(state.copyWith(deleting: true));
    final r = await _repo.deleteAccount();
    if (isClosed) return r;
    emit(
      r.isOk
          ? state.copyWith(
              deleting: false,
              account: () => null,
              devices: () => null,
            )
          : state.copyWith(deleting: false),
    );
    if (r.isOk) _terms?.signedOut();
    return r;
  }

  /// The "signed out elsewhere" notice was shown.
  void sessionEndedSeen() => emit(state.copyWith(sessionEnded: false));

  @override
  Future<void> close() async {
    await _revoked.cancel();
    await super.close();
  }
}
