import 'dart:async';

import 'package:camstead/features/lock/data/biometrics.dart';
import 'package:camstead/features/lock/data/lock_store.dart';
import 'package:camstead/features/lock/data/screen_privacy.dart';
import 'package:camstead/features/lock/domain/lock_policy.dart';
import 'package:camstead/features/lock/domain/lock_secret.dart';
import 'package:camstead/features/lock/domain/lock_settings.dart';
import 'package:clock/clock.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter/widgets.dart' show AppLifecycleState;
import 'package:flutter_bloc/flutter_bloc.dart';

enum LockEffect { wrong, unlocked }

class AppLockState extends Equatable {
  const AppLockState({
    this.loaded = false,
    this.settings = const LockSettings(),
    this.method,
    this.length = 0,
    this.locked = false,
    this.biometrics,
    this.attempts = const LockAttempts(),
    this.checking = false,
    this.authenticating = false,
    this.effect,
    this.effectId = 0,
  });

  final bool loaded;
  final LockSettings settings;

  /// PIN or pattern while the lock is on.
  final LockMethod? method;

  /// Digits in the PIN or dots in the pattern.
  final int length;

  /// The lock screen covers the app.
  final bool locked;

  /// What this phone offers (null: none, or not checked yet).
  final BiometricKind? biometrics;
  final LockAttempts attempts;

  /// A PIN or pattern is being checked (Argon2id, a moment).
  final bool checking;

  /// The OS biometric prompt is up.
  final bool authenticating;
  final LockEffect? effect;
  final int effectId;

  bool get enabled => settings.enabled && method != null;

  /// Biometrics are on and this phone has them.
  bool get canUseBiometrics =>
      enabled && settings.biometrics && biometrics != null;

  AppLockState copyWith({
    bool? loaded,
    LockSettings? settings,
    LockMethod? method,
    bool clearMethod = false,
    int? length,
    bool? locked,
    BiometricKind? biometrics,
    bool clearBiometrics = false,
    LockAttempts? attempts,
    bool? checking,
    bool? authenticating,
    LockEffect? effect,
  }) => AppLockState(
    loaded: loaded ?? this.loaded,
    settings: settings ?? this.settings,
    method: clearMethod ? null : method ?? this.method,
    length: length ?? this.length,
    locked: locked ?? this.locked,
    biometrics: clearBiometrics ? null : biometrics ?? this.biometrics,
    attempts: attempts ?? this.attempts,
    checking: checking ?? this.checking,
    authenticating: authenticating ?? this.authenticating,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    loaded,
    settings,
    method,
    length,
    locked,
    biometrics,
    attempts,
    checking,
    authenticating,
    effect,
    effectId,
  ];
}

/// The app lock (ADR 0009 decision 4): one per app, on the phone only.
/// Locks on a cold start and on return from the background after the
/// chosen time, unlocks with the PIN or pattern (back-off after five wrong
/// attempts) or biometrics, and holds the App lock settings.
class AppLockCubit extends Cubit<AppLockState> {
  AppLockCubit({
    required LockStore store,
    required LockSecrets secrets,
    required Biometrics biometrics,
    required ScreenPrivacy privacy,
    required Clock clock,
    required Future<void> Function() forgetHubs,
    bool Function()? hasHubs,
  }) : _store = store,
       _secrets = secrets,
       _biometrics = biometrics,
       _privacy = privacy,
       _clock = clock,
       _forgetHubs = forgetHubs,
       _hasHubs = hasHubs,
       super(const AppLockState());

  final LockStore _store;
  final LockSecrets _secrets;
  final Biometrics _biometrics;
  final ScreenPrivacy _privacy;
  final Clock _clock;
  final Future<void> Function() _forgetHubs;
  final bool Function()? _hasHubs;

  LockCredential? _credential;
  DateTime? _backgroundSince;
  bool _foreground = true;
  bool _prompted = false;

  /// The current PIN or pattern was just entered in settings: one change
  /// (or turning the lock off) is allowed.
  bool _mayChange = false;

  /// The OS prompt's line; the gate sets it from the app's strings.
  String biometricReason = 'Unlock';

  DateTime now() => _clock.now();

  /// Cold start: locked when the lock is on.
  Future<void> load() async {
    var settings = await _store.settings();
    var credential = await _store.credential();
    if (settings.enabled && credential == null) {
      settings = settings.copyWith(enabled: false, biometrics: false);
      await _store.saveSettings(settings);
    } else if (!settings.enabled && credential != null) {
      if (_hasHubs?.call() ?? false) {
        // Plaintext prefs lost `enabled` while hubs remain: stay locked.
        settings = settings.copyWith(enabled: true);
        await _store.saveSettings(settings);
      } else {
        // Left from an earlier install with no hubs paired.
        await _store.clearSecret();
        credential = null;
      }
    }
    _credential = credential;
    final attempts = credential == null
        ? const LockAttempts()
        : (await _store.attempts()).normalized(now());
    final bio = settings.enabled && settings.biometrics
        ? await _biometrics.available()
        : null;
    if (settings.hideInSwitcher) await _privacy.setSecure(on: true);
    if (isClosed) return;
    _prompted = false;
    emit(
      AppLockState(
        loaded: true,
        settings: settings,
        method: credential?.method,
        length: credential?.length ?? 0,
        locked: credential != null,
        biometrics: bio,
        attempts: attempts,
      ),
    );
  }

  /// From the gate: locks on return after the chosen time (or at once on
  /// leaving with "Immediately"), and offers biometrics again on return.
  void lifecycleChanged(AppLifecycleState s) {
    switch (s) {
      case AppLifecycleState.resumed:
        _foreground = true;
        final since = _backgroundSince;
        _backgroundSince = null;
        if (since == null) return;
        if (state.enabled &&
            !state.locked &&
            LockPolicy.lockOnReturn(
              now().difference(since),
              state.settings.lockAfter,
            )) {
          _lock();
        }
        if (state.locked) {
          _prompted = false;
          unawaited(promptBiometrics());
        }
      case AppLifecycleState.hidden || AppLifecycleState.paused:
        _foreground = false;
        // Some phones pause the app under the OS prompt.
        if (state.authenticating) return;
        _backgroundSince ??= now();
        if (state.enabled &&
            !state.locked &&
            state.settings.lockAfter == LockAfter.immediately) {
          _lock();
        }
      case AppLifecycleState.inactive || AppLifecycleState.detached:
        break;
    }
  }

  void _lock() {
    _prompted = false;
    _mayChange = false;
    emit(state.copyWith(locked: true));
  }

  /// The lock screen is showing: offer biometrics once, if they're on.
  Future<void> promptBiometrics() async {
    if (_prompted ||
        !_foreground ||
        !state.locked ||
        !state.canUseBiometrics ||
        state.authenticating) {
      return;
    }
    _prompted = true;
    await unlockWithBiometrics();
  }

  /// The biometrics button. True when it unlocked.
  Future<bool> unlockWithBiometrics() async {
    if (!state.locked || !state.canUseBiometrics || state.authenticating) {
      return false;
    }
    final ok = await _authenticate();
    if (!ok || isClosed) return false;
    await _unlocked();
    return true;
  }

  Future<bool> _authenticate() async {
    emit(state.copyWith(authenticating: true));
    final r = await _biometrics.authenticate(biometricReason);
    if (isClosed) return false;
    emit(
      state.copyWith(
        authenticating: false,
        clearBiometrics: r == BiometricResult.unavailable,
      ),
    );
    return r == BiometricResult.success;
  }

  /// Checks [secret] against the stored PIN or pattern. A wrong one counts
  /// (saved before checking, so killing the app mid-check doesn't reset the
  /// count); five in a row start the wait.
  Future<bool> verify(String secret) async {
    final c = _credential;
    if (c == null || state.checking || state.attempts.waiting(now())) {
      return false;
    }
    if (!LockSecrets.isValid(c.method, secret)) {
      // Too short to be one (a stray touch on the pattern): wrong, but it
      // doesn't count.
      emit(state.copyWith(effect: LockEffect.wrong));
      return false;
    }
    final failed = state.attempts.failed(now());
    emit(state.copyWith(checking: true));
    await _store.saveAttempts(failed);
    final ok = await _secrets.verify(c, secret);
    if (ok) {
      await _store.saveAttempts(const LockAttempts());
      if (!state.locked) _mayChange = true;
    }
    if (isClosed) return ok;
    emit(
      state.copyWith(
        checking: false,
        attempts: ok ? const LockAttempts() : failed,
        effect: ok ? null : LockEffect.wrong,
      ),
    );
    return ok;
  }

  /// The lock screen's PIN or pattern. True when it unlocked.
  Future<bool> submit(String secret) async {
    if (!state.locked) return false;
    final ok = await verify(secret);
    if (ok && !isClosed) await _unlocked();
    return ok;
  }

  Future<void> _unlocked() async {
    if (state.attempts != const LockAttempts()) {
      await _store.saveAttempts(const LockAttempts());
    }
    if (isClosed) return;
    emit(
      state.copyWith(
        locked: false,
        attempts: const LockAttempts(),
        effect: LockEffect.unlocked,
      ),
    );
  }

  /// "Forgot it?": the only way out is to forget this phone's hubs (pair
  /// again later); the lock goes with them.
  Future<void> forgot() async {
    await _forgetHubs();
    await _clear();
    if (isClosed) return;
    emit(state.copyWith(locked: false, effect: LockEffect.unlocked));
  }

  Future<void> _clear() async {
    await _store.clearSecret();
    _credential = null;
    _mayChange = false;
    final s = state.settings.copyWith(enabled: false, biometrics: false);
    await _store.saveSettings(s);
    if (isClosed) return;
    emit(
      state.copyWith(
        settings: s,
        clearMethod: true,
        length: 0,
        attempts: const LockAttempts(),
      ),
    );
  }

  // Settings (App lock screen). Turning the lock off and changing the PIN,
  // pattern or method need the current one first ([verify]).

  /// Turns the lock on with a new PIN or pattern. Hiding the app in the
  /// switcher comes on with it. False when it's already on.
  Future<bool> enable(LockMethod method, String secret) async {
    if (state.enabled) return false;
    await _setSecret(method, secret);
    final s = state.settings.copyWith(enabled: true, hideInSwitcher: true);
    await _store.saveSettings(s);
    await _privacy.setSecure(on: true);
    if (isClosed) return true;
    emit(state.copyWith(settings: s));
    return true;
  }

  /// A new PIN or pattern (or a new method), after [verify].
  Future<bool> change(LockMethod method, String secret) async {
    if (!state.enabled || !_mayChange) return false;
    _mayChange = false;
    await _setSecret(method, secret);
    return true;
  }

  Future<void> _setSecret(LockMethod method, String secret) async {
    final c = await _secrets.create(method, secret);
    await _store.saveCredential(c);
    await _store.saveAttempts(const LockAttempts());
    _credential = c;
    if (isClosed) return;
    emit(
      state.copyWith(
        method: method,
        length: c.length,
        attempts: const LockAttempts(),
      ),
    );
  }

  /// Turns the lock off, after [verify].
  Future<bool> disable() async {
    if (!state.enabled || !_mayChange) return false;
    await _clear();
    return true;
  }

  /// Checks what the phone offers (the settings screen asks on open).
  Future<void> refreshBiometrics() async {
    final b = await _biometrics.available();
    if (isClosed) return;
    emit(state.copyWith(biometrics: b, clearBiometrics: b == null));
  }

  /// Turning biometrics on asks for them once, so a face or finger that
  /// doesn't work isn't saved. True when the setting changed.
  Future<bool> setBiometrics({required bool on}) async {
    if (on) {
      if (state.biometrics == null || !state.enabled) return false;
      if (!await _authenticate()) return false;
    }
    await _save(state.settings.copyWith(biometrics: on));
    return true;
  }

  Future<void> setLockAfter(LockAfter after) =>
      _save(state.settings.copyWith(lockAfter: after));

  Future<void> setHideInSwitcher({required bool on}) async {
    await _save(state.settings.copyWith(hideInSwitcher: on));
    await _privacy.setSecure(on: on);
  }

  Future<void> setHidePictures({required bool on}) =>
      _save(state.settings.copyWith(hidePictures: on));

  Future<void> _save(LockSettings s) async {
    await _store.saveSettings(s);
    if (isClosed) return;
    emit(state.copyWith(settings: s));
  }
}
