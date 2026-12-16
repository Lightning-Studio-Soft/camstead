import 'dart:async';

import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/legal/terms.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

/// Why the agreement is asked: before setting Camstead up, or because the
/// terms changed since this account or device agreed.
enum TermsAsk { firstRun, updated }

class TermsState extends Equatable {
  const TermsState({
    this.device,
    this.account,
    this.signedIn = false,
    this.asked = false,
  });

  /// The version this device agreed to (LocalPrefs), with or without an
  /// account.
  final String? device;

  /// The signed-in account's record as the cloud last said it; null until
  /// read, offline, or from an older cloud (none of which blocks).
  final TermsRecord? account;
  final bool signedIn;

  /// The "We've updated our terms" sheet was shown in this run.
  final bool asked;

  /// What agreeing records: the cloud's version in force when it said,
  /// else this build's.
  String get version => account?.current ?? kTermsVersion;

  /// Agreement is needed now. Signed in: the cloud says a newer version is
  /// in force than the account accepted, and this device hasn't agreed to
  /// it either (that agreement is posted on the next check). With no
  /// account: this build's version is newer than the device's.
  bool get due => signedIn
      ? (account?.due ?? false) && termsNewer(account!.current, device)
      : termsNewer(kTermsVersion, device);

  TermsState copyWith({
    String? device,
    TermsRecord? Function()? account,
    bool? signedIn,
    bool? asked,
  }) => TermsState(
    device: device ?? this.device,
    account: account == null ? this.account : account(),
    signedIn: signedIn ?? this.signedIn,
    asked: asked ?? this.asked,
  );

  @override
  List<Object?> get props => [device, account, signedIn, asked];
}

/// The terms: who agreed to which version (contracts/accounts.md
/// "Accepting the terms"). The app asks; the cloud only records. Nothing
/// here stops alerts, live view or the hub: only account actions wait
/// ([ensureAgreed]), and offline never blocks.
class TermsCubit extends Cubit<TermsState> {
  TermsCubit({
    required LocalPrefs prefs,
    required AppClock clock,
    AccountRepository? repository,
    this.presenter,
  }) : _prefs = prefs,
       _clock = clock,
       _repo = repository,
       super(TermsState(device: prefs.getString(LocalPrefs.kTermsVersion)));

  final LocalPrefs _prefs;
  final AppClock _clock;

  /// Null when the build has no account (no `CLOUD_URL`).
  final AccountRepository? _repo;

  /// Shows the agreement and answers whether the person agreed (set by
  /// the app: the terms sheet over the root navigator).
  Future<bool> Function(TermsAsk ask)? presenter;

  var _checked = false;

  /// Reads whether this phone is signed in (works offline). The record
  /// kept with the session isn't trusted for the gate: only the cloud's
  /// answer in [check] is, so offline never blocks.
  Future<void> start() async {
    final account = await _repo?.load();
    if (isClosed) return;
    emit(state.copyWith(signedIn: account != null));
  }

  /// Once a run (app start, the home screen): the account's record from
  /// the cloud. An agreement this device kept for the version in force is
  /// posted now. Offline or unreachable: nothing changes.
  Future<void> check() async {
    if (_checked) return;
    _checked = true;
    final repo = _repo;
    if (repo == null || await repo.load() == null) {
      if (!isClosed) emit(state.copyWith(signedIn: false, account: () => null));
      return;
    }
    final r = await repo.refreshAccount();
    if (isClosed) return;
    final Account account;
    switch (r) {
      case Ok(:final value):
        account = value;
      case Err(:final failure):
        Log.w('terms', 'account not read; asking next time', failure);
        _checked = false;
        return;
    }
    final record = account.terms;
    emit(state.copyWith(signedIn: true, account: () => record));
    if (record != null &&
        record.due &&
        !termsNewer(record.current, state.device)) {
      await _post(record.current);
    }
  }

  /// The person agreed (the sheet's Agree, the first-run step): kept on
  /// the device, and posted when signed in. Always true: a post that
  /// fails is retried on the next [check].
  Future<bool> agree() async {
    final version = state.version;
    await _keep(version);
    if (state.signedIn) await _post(version);
    return true;
  }

  /// A sign-in happened under the terms line: its agreement (and so any
  /// the device kept) is posted for the account.
  Future<void> signedIn(Account account) async {
    _checked = true;
    final version = account.terms?.current ?? kTermsVersion;
    emit(state.copyWith(signedIn: true, account: () => account.terms));
    await _keep(version);
    await _post(version);
  }

  void signedOut() {
    _checked = false;
    emit(state.copyWith(signedIn: false, account: () => null));
  }

  /// The "We've updated our terms" sheet was shown in this run.
  void asked() => emit(state.copyWith(asked: true));

  /// Before an account action (a purchase, sharing, settings sync, Cloud
  /// AI): asks for agreement when it's due. True when the action may go
  /// on.
  Future<bool> ensureAgreed() => _ask(TermsAsk.updated);

  /// Before setting Camstead up with no account (Get started, pairing).
  Future<bool> ensureAgreedFirst() => _ask(TermsAsk.firstRun);

  /// One sheet at a time: a second tap waits on the first's answer.
  Future<bool>? _asking;

  Future<bool> _ask(TermsAsk ask) async {
    // An account action asks the cloud first (once a run; offline, it goes
    // on).
    if (ask == TermsAsk.updated) await check();
    if (!state.due) return true;
    final show = presenter;
    if (show == null) return true;
    final asking = _asking ??= show(ask);
    try {
      return await asking;
    } finally {
      if (identical(_asking, asking)) _asking = null;
    }
  }

  Future<void> _keep(String version) async {
    if (!termsNewer(version, state.device)) return;
    await _prefs.setString(LocalPrefs.kTermsVersion, version);
    await _prefs.setString(
      LocalPrefs.kTermsAcceptedAt,
      _clock.now().toUtc().toIso8601String(),
    );
    if (!isClosed) emit(state.copyWith(device: version));
  }

  Future<void> _post(String version) async {
    final repo = _repo;
    if (repo == null) return;
    final r = await repo.acceptTerms(version);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(account: () => value));
      case Err(:final failure):
        Log.w('terms', 'agreement not posted; posting next time', failure);
    }
  }
}

/// Before an account action: the agreement when it's due (always true
/// where the app has no [TermsCubit], as in most tests).
Future<bool> agreeToTermsFirst() async {
  final g = GetIt.I;
  if (!g.isRegistered<TermsCubit>()) return true;
  return await g<TermsCubit>().ensureAgreed();
}

/// Before setting Camstead up (Get started, pairing; a computer's first
/// run too): "Before you start" when this device hasn't agreed.
Future<bool> agreeToTermsBeforeSetup() async {
  final g = GetIt.I;
  if (!g.isRegistered<TermsCubit>()) return true;
  return await g<TermsCubit>().ensureAgreedFirst();
}
