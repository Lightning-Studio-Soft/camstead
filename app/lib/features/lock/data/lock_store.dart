import 'dart:convert';

import 'package:camstead/core/push/push_delivery.dart'
    show hideLockScreenPicturesKey;
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/lock/domain/lock_policy.dart';
import 'package:camstead/features/lock/domain/lock_secret.dart';
import 'package:camstead/features/lock/domain/lock_settings.dart';

/// Where the app lock lives on the phone: settings in prefs, the PIN or
/// pattern hash and the wrong-attempt count in secure storage (Keychain /
/// Keystore). A hash without settings is left from an earlier install (the
/// iOS Keychain outlives the app) or a reset, and is dropped on load.
class LockStore {
  LockStore({
    required SecretStore secrets,
    required LocalPrefs prefs,
    this.onPicturesChanged,
  }) : _secrets = secrets,
       _prefs = prefs;

  final SecretStore _secrets;
  final LocalPrefs _prefs;

  /// "Hide pictures on the lock screen" changed: iOS's notification
  /// extension reads it from the push share (`PushService.updateShare`).
  final Future<void> Function()? onPicturesChanged;

  static const settingsKey = 'lock.settings';
  static const credentialKey = 'lock.credential';
  static const attemptsKey = 'lock.attempts';

  Future<LockSettings> settings() async {
    final raw = _prefs.getString(settingsKey);
    var s = const LockSettings();
    if (raw != null) {
      try {
        s = LockSettings.fromJson(
          (jsonDecode(raw) as Map).cast<String, dynamic>(),
        );
      } on Object {
        /* Unreadable: defaults (lock off). */
      }
    }
    final hide = await _secrets.read(hideLockScreenPicturesKey);
    return s.copyWith(hidePictures: hide != 'false');
  }

  Future<void> saveSettings(LockSettings s) async {
    await _prefs.setString(settingsKey, jsonEncode(s.toJson()));
    final before = await _secrets.read(hideLockScreenPicturesKey);
    await _secrets.write(hideLockScreenPicturesKey, '${s.hidePictures}');
    if (before != '${s.hidePictures}') await onPicturesChanged?.call();
  }

  Future<LockCredential?> credential() async {
    final raw = await _secrets.read(credentialKey);
    if (raw == null) return null;
    try {
      return LockCredential.fromJson(
        (jsonDecode(raw) as Map).cast<String, dynamic>(),
      );
    } on Object {
      return null;
    }
  }

  Future<void> saveCredential(LockCredential c) =>
      _secrets.write(credentialKey, jsonEncode(c.toJson()));

  Future<LockAttempts> attempts() async {
    final raw = await _secrets.read(attemptsKey);
    if (raw == null) return const LockAttempts();
    try {
      return LockAttempts.fromJson(
        (jsonDecode(raw) as Map).cast<String, dynamic>(),
      );
    } on Object {
      return const LockAttempts();
    }
  }

  Future<void> saveAttempts(LockAttempts a) =>
      _secrets.write(attemptsKey, jsonEncode(a.toJson()));

  /// Forgets the PIN or pattern and the attempt count.
  Future<void> clearSecret() async {
    await _secrets.delete(credentialKey);
    await _secrets.delete(attemptsKey);
  }
}
