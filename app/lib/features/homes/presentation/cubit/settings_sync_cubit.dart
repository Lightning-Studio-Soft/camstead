import 'dart:async';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/account/presentation/cubit/terms_cubit.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/domain/homes_repository.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// The settings that sync: the Appearance ([ThemeCubit]).
abstract interface class SyncedAppearance {
  Appearance get current;
  Stream<Appearance> get changes;
  Future<void> apply(Appearance appearance);
}

class ThemeAppearance implements SyncedAppearance {
  ThemeAppearance(this._themes);
  final ThemeCubit _themes;

  @override
  Appearance get current => _themes.state.appearance;

  @override
  Stream<Appearance> get changes =>
      _themes.stream.map((s) => s.appearance).distinct();

  @override
  Future<void> apply(Appearance appearance) =>
      _themes.update((_) => appearance);
}

class SettingsSyncState extends Equatable {
  const SettingsSyncState({
    this.enabled = false,
    this.busy = false,
    this.needsPlus = false,
    this.needsSignIn = false,
    this.failure,
    this.revision = 0,
  });

  final bool enabled;
  final bool busy;

  /// The account's plan doesn't include settings sync.
  final bool needsPlus;
  final bool needsSignIn;
  final AppFailure? failure;

  /// The last revision read or written.
  final int revision;

  SettingsSyncState copyWith({
    bool? enabled,
    bool? busy,
    bool? needsPlus,
    bool? needsSignIn,
    AppFailure? Function()? failure,
    int? revision,
  }) => SettingsSyncState(
    enabled: enabled ?? this.enabled,
    busy: busy ?? this.busy,
    needsPlus: needsPlus ?? this.needsPlus,
    needsSignIn: needsSignIn ?? this.needsSignIn,
    failure: failure == null ? this.failure : failure(),
    revision: revision ?? this.revision,
  );

  @override
  List<Object?> get props => [
    enabled,
    busy,
    needsPlus,
    needsSignIn,
    failure,
    revision,
  ];
}

/// Settings sync (Plus, contracts/homes.md §5): the Appearance shared by
/// the account's phones. Off by default. Turning it on (and each start)
/// takes what the account has, or gives it this phone's; each change goes
/// up. When another phone wrote first (`409`), the newest read wins the
/// revision and this phone's change goes up on top of it: last writer
/// wins. Keys the app doesn't know are kept. Turning it off deletes the
/// account's copy (this phone keeps its own settings); offline, at the next
/// start.
class SettingsSyncCubit extends Cubit<SettingsSyncState> {
  SettingsSyncCubit({
    required HomesRepository homes,
    required SyncedAppearance appearance,
    required LocalPrefs prefs,
    required Future<String?> Function() accountId,
    this.agreeFirst = agreeToTermsFirst,
  }) : _homes = homes,
       _appearance = appearance,
       _prefs = prefs,
       _accountId = accountId,
       super(SettingsSyncState(enabled: prefs.getBool(enabledKey) ?? false));

  /// Turning sync on waits for the terms when they changed.
  final Future<bool> Function() agreeFirst;

  static const enabledKey = 'homes.settingsSync';

  /// The account this phone syncs with, so that turning sync off deletes
  /// the right copy.
  static const accountKey = 'homes.settingsSyncAccount';

  /// The account whose copy is still to be deleted.
  static const forgetKey = 'homes.settingsSyncForget';

  final HomesRepository _homes;
  final SyncedAppearance _appearance;
  final LocalPrefs _prefs;
  final Future<String?> Function() _accountId;
  StreamSubscription<Appearance>? _changes;

  /// The whole document as last read, so unknown keys survive.
  Json _remote = const {};

  /// What was last applied from the account (not sent back).
  Appearance? _applied;

  /// At app start: follows the account when sync is on.
  Future<void> start() async {
    final account = await _accountId();
    if (isClosed || account == null) return;
    if (!state.enabled) {
      await _forget(account);
      return;
    }
    await _prefs.setString(accountKey, account);
    await _pull();
  }

  /// Deletes [account]'s copy if that's still to be done.
  Future<void> _forget(String account) async {
    if (_prefs.getString(forgetKey) != account) return;
    final r = await _homes.deleteSettings();
    // A cloud from before this route has nothing more to say (404).
    if (r.failureOrNull case final f? when f.kind != FailureKind.notFound) {
      return;
    }
    // Turned on again meanwhile: that cleared it.
    if (_prefs.getString(forgetKey) == account) {
      await _prefs.remove(forgetKey);
    }
  }

  Future<void> setEnabled({required bool on}) async {
    if (!on) {
      await _stop(after: _pushing);
      return;
    }
    final account = await _accountId();
    if (account == null) {
      if (!isClosed) emit(state.copyWith(needsSignIn: true));
      return;
    }
    if (!await agreeFirst() || isClosed) return;
    if (isClosed) return;
    await _prefs.setBool(enabledKey, value: true);
    await _prefs.setString(accountKey, account);
    await _prefs.remove(forgetKey);
    emit(state.copyWith(enabled: true, needsPlus: false, needsSignIn: false));
    await _pull();
  }

  /// Stops, and deletes the account's copy once [after] is done: a change on
  /// its way up would put it back.
  Future<void> _stop({Future<void>? after}) async {
    await _changes?.cancel();
    _changes = null;
    await _prefs.setBool(enabledKey, value: false);
    final account = _prefs.getString(accountKey) ?? await _accountId();
    if (account != null) await _prefs.setString(forgetKey, account);
    await _prefs.remove(accountKey);
    if (!isClosed) {
      emit(state.copyWith(enabled: false, busy: false, revision: 0));
    }
    await after;
    if (account != null && account == await _accountId()) {
      await _forget(account);
    }
  }

  /// The account's settings, applied here; or this phone's, sent up.
  Future<void> _pull() async {
    emit(state.copyWith(busy: true, failure: () => null));
    final r = await _homes.settings();
    if (isClosed) return;
    switch (r) {
      case Err(:final failure):
        await _failed(failure);
        return;
      case Ok(:final value):
        _remote = value.settings ?? const {};
        emit(state.copyWith(busy: false, revision: value.revision));
        final remote = _remote['appearance'];
        if (remote is Map) {
          final a = Appearance.fromJson(remote.cast<String, dynamic>());
          _applied = a;
          if (a != _appearance.current) await _appearance.apply(a);
        } else {
          await _send(_appearance.current);
        }
    }
    _changes ??= _appearance.changes.listen((a) {
      if (a == _applied) return;
      _applied = null;
      unawaited(_send(a));
    });
  }

  /// The change going up, for turning sync off to wait for.
  Future<void> _pushing = Future.value();

  Future<void> _send(Appearance a) => _pushing = _push(a);

  Future<void> _push(Appearance a, {bool retried = false}) async {
    if (isClosed || !state.enabled) return;
    final doc = {..._remote, 'appearance': a.toJson()};
    final r = await _homes.putSettings(
      SettingsPut(settings: doc, revision: state.revision),
    );
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        _remote = value.settings ?? doc;
        emit(state.copyWith(revision: value.revision, failure: () => null));
      case Err(:final failure) when failure.code == 'conflict' && !retried:
        // Another phone wrote first: read its revision, then this change.
        final latest = await _homes.settings();
        if (isClosed) return;
        if (latest case Ok(:final value)) {
          _remote = value.settings ?? const {};
          emit(state.copyWith(revision: value.revision));
          await _push(a, retried: true);
        } else {
          await _failed(latest.failureOrNull!);
        }
      case Err(:final failure):
        await _failed(failure);
    }
  }

  Future<void> _failed(AppFailure f) async {
    if (f.code == 'plan_required') {
      await _stop();
      if (!isClosed) emit(state.copyWith(needsPlus: true));
      return;
    }
    if (!isClosed) emit(state.copyWith(busy: false, failure: () => f));
  }

  @override
  Future<void> close() async {
    await _changes?.cancel();
    await super.close();
  }
}
