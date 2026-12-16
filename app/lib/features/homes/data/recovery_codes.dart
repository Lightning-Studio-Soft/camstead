import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/homes/domain/homes_crypto.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';

/// The account's recovery code on this phone (ADR 0028), one per account.
/// On iOS the item syncs through iCloud Keychain to the owner's other
/// devices; on Android it stays in the Keystore, and the code shown once
/// (and on demand) is what the owner keeps.
class RecoveryCodes {
  RecoveryCodes(this._secrets);

  /// The phone's keychain, synchronizable on iOS.
  factory RecoveryCodes.keychain() => RecoveryCodes(
    SecureSecretStore(
      const FlutterSecureStorage(
        iOptions: IOSOptions(
          synchronizable: true,
          accessibility: KeychainAccessibility.unlocked,
        ),
        mOptions: SecureSecretStore.macOptions,
      ),
    ),
  );

  final SecretStore _secrets;

  static String key(String accountId) => 'homes.recovery.$accountId';

  Future<RecoveryCode?> read(String accountId) async {
    final raw = await _secrets.read(key(accountId));
    return raw == null ? null : RecoveryCode.tryParse(raw);
  }

  Future<void> save(String accountId, RecoveryCode code) =>
      _secrets.write(key(accountId), code.plain);
}
