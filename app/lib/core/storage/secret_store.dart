import 'package:camstead/core/logging/log.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';

/// Secrets: hub device tokens (`hub.<id>.token`) and the device's Ed25519
/// seed. Keychain / Android Keystore-backed storage in the app, memory in
/// tests.
abstract interface class SecretStore {
  Future<String?> read(String key);
  Future<void> write(String key, String value);
  Future<void> delete(String key);
  Future<void> deleteAll();
}

class SecureSecretStore implements SecretStore {
  SecureSecretStore([FlutterSecureStorage? storage])
    : _storage = storage ?? const FlutterSecureStorage(mOptions: macOptions);

  /// macOS (ADR 0109): the login keychain, kept to this app by its
  /// signature. The data protection keychain needs a provisioning profile,
  /// which a direct download and a local build don't have. Windows keeps
  /// secrets with DPAPI, Linux in the Secret Service (libsecret: GNOME
  /// Keyring, KWallet; [keyringWorks]).
  static const macOptions = MacOsOptions(usesDataProtectionKeychain: false);

  final FlutterSecureStorage _storage;

  @override
  Future<String?> read(String key) => _storage.read(key: key);

  @override
  Future<void> write(String key, String value) =>
      _storage.write(key: key, value: value);

  @override
  Future<void> delete(String key) => _storage.delete(key: key);

  @override
  Future<void> deleteAll() => _storage.deleteAll();
}

class MemorySecretStore implements SecretStore {
  final Map<String, String> values = {};

  @override
  Future<String?> read(String key) async => values[key];

  @override
  Future<void> write(String key, String value) async => values[key] = value;

  @override
  Future<void> delete(String key) async => values.remove(key);

  @override
  Future<void> deleteAll() async => values.clear();
}

/// Whether [secrets] keeps a value (ADR 0109): a Linux desktop without a
/// Secret Service (no GNOME Keyring or KWallet running) can't, and the app
/// then says so instead of failing at pairing.
Future<bool> keyringWorks(SecretStore secrets) async {
  const key = 'keyring.check';
  try {
    await secrets.write(key, '1');
    final back = await secrets.read(key);
    await secrets.delete(key);
    return back == '1';
  } on Object catch (e) {
    Log.w('secrets', 'no keyring', e);
    return false;
  }
}
