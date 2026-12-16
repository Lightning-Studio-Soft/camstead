import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/cloud_recording/domain/clip_keys.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';

/// The account's clip keyring on this phone (ADR 0035), one per account,
/// kept as its key file. Like the recovery code: on iOS the item syncs
/// through iCloud Keychain to the owner's other devices; on Android it stays
/// in the Keystore, and the cloud's sealed copy or a key file brings it to a
/// new phone.
class ClipKeyStore {
  ClipKeyStore(this._secrets);

  /// The phone's keychain, synchronizable on iOS.
  factory ClipKeyStore.keychain() => ClipKeyStore(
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

  static String key(String accountId) => 'recording.clipKeys.$accountId';

  Future<ClipKeyring?> read(String accountId) async {
    final raw = await _secrets.read(key(accountId));
    return raw == null ? null : await ClipKeyring.parse(raw);
  }

  Future<void> save(String accountId, ClipKeyring ring) =>
      _secrets.write(key(accountId), ring.toKeyFile());
}
