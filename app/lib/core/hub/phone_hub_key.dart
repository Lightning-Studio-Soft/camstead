import 'dart:convert';
import 'dart:math';

import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:flutter/services.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';

/// Where the phone hub's key lives: the Keychain on iOS (this device only,
/// never synced), behind the Android Keystore on Android (ADR 0044); on a
/// computer (ADR 0109) the login keychain (macOS), the Credential Manager
/// (Windows) or the Secret Service (Linux).
abstract interface class HubKeyVault {
  /// The key, or null when there's none: never made, or gone (a phone
  /// restored without it). Throws when the store can't be read now.
  Future<Uint8List?> read();

  /// Keeps [key] unless a key is kept already, and answers the one kept.
  Future<Uint8List> keep(Uint8List key);
}

/// The key that seals the camera passwords and the other secrets of the
/// hub inside the app ("Phone only", ADR 0044). It's made once, kept in
/// the platform's secure storage, and handed to the hub each time it
/// starts. Never logged, never synced, never sent anywhere else.
class PhoneHubKey {
  PhoneHubKey({required HubKeyVault vault, Random? random})
    : _vault = vault,
      _random = random ?? Random.secure();

  /// 256 bits.
  static const length = 32;

  final HubKeyVault _vault;
  final Random _random;
  Future<Uint8List>? _key;

  /// The key, made the first time. A failed read is an error, never a new
  /// key: a key that's only out of reach for now must not be replaced.
  Future<Uint8List> obtain() async {
    final pending = _key ??= _obtain();
    try {
      return await pending;
    } on Object {
      if (identical(_key, pending)) _key = null;
      rethrow;
    }
  }

  Future<Uint8List> _obtain() async {
    final kept = await _vault.read();
    if (kept != null && kept.length == length) return kept;
    final fresh = Uint8List.fromList(
      List<int>.generate(length, (_) => _random.nextInt(256)),
    );
    final key = await _vault.keep(fresh);
    if (key.length != length) {
      throw StateError('the phone hub key has ${key.length} bytes');
    }
    Log.i(
      'phone-hub',
      _same(key, fresh)
          ? 'made the key that seals its secrets'
          : 'uses the key kept meanwhile',
    );
    return key;
  }

  static bool _same(Uint8List a, Uint8List b) {
    if (a.length != b.length) return false;
    var d = 0;
    for (var i = 0; i < a.length; i++) {
      d |= a[i] ^ b[i];
    }
    return d == 0;
  }

  /// base64url without padding, as the hub reads it (`secretKey`).
  static String encode(Uint8List key) =>
      base64Url.encode(key).replaceAll('=', '');

  /// The vault of this platform ([caps]: tests say which).
  static HubKeyVault platformVault([PlatformCaps? caps]) =>
      switch ((caps ?? PlatformCaps.current).os) {
        AppOs.android => AndroidHubKeyVault(),
        AppOs.ios => KeychainHubKeyVault(),
        AppOs.macos => KeychainHubKeyVault.macos(),
        AppOs.windows || AppOs.linux => SecureStorageHubKeyVault.desktop(),
      };
}

/// One item in flutter_secure_storage under its own [item] name, so no
/// other secret's name ever takes it. Windows keeps it under an AES key
/// the Credential Manager holds (DPAPI, this computer only:
/// `CRED_PERSIST_LOCAL_MACHINE`); Linux in the Secret Service (libsecret:
/// GNOME Keyring, KWallet), which the app needs anyway (ADR 0109: without
/// one it shows "Keyring needed").
class SecureStorageHubKeyVault implements HubKeyVault {
  SecureStorageHubKeyVault(this._storage, {this.item = 'key'});

  /// Windows and Linux: the app's own storage, its own item name.
  SecureStorageHubKeyVault.desktop([FlutterSecureStorage? storage])
    : this(storage ?? const FlutterSecureStorage(), item: desktopItem);

  static const desktopItem = 'camstead.phone_hub.key';

  final FlutterSecureStorage _storage;
  final String item;

  @override
  Future<Uint8List?> read() async {
    final raw = await _storage.read(key: item);
    if (raw == null) return null;
    try {
      final key = base64Url.decode(base64Url.normalize(raw));
      return key.length == PhoneHubKey.length ? key : null;
    } on FormatException {
      return null;
    }
  }

  @override
  Future<Uint8List> keep(Uint8List key) async {
    final kept = await read();
    if (kept != null) return kept;
    await _storage.write(key: item, value: base64Url.encode(key));
    return await read() ?? key;
  }
}

/// iOS: one Keychain item, readable after the first unlock and only on
/// this device (`kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`), so a
/// backup or iCloud never carries it. Its own account, so clearing another
/// store's items never takes it.
///
/// macOS ([KeychainHubKeyVault.macos], the desktop hub): the same item in
/// the login keychain. It never syncs (iCloud Keychain carries only the
/// data protection keychain's items, which need a provisioning profile a
/// direct download doesn't have, ADR 0109), and only this app's signature
/// reads it without asking.
class KeychainHubKeyVault extends SecureStorageHubKeyVault {
  KeychainHubKeyVault([FlutterSecureStorage? storage])
    : super(storage ?? const FlutterSecureStorage(iOptions: options));

  KeychainHubKeyVault.macos([FlutterSecureStorage? storage])
    : super(storage ?? const FlutterSecureStorage(mOptions: macOptions));

  static const options = IOSOptions(
    accountName: 'camstead.phone_hub',
    accessibility: KeychainAccessibility.first_unlock_this_device,
  );

  static const macOptions = MacOsOptions(
    accountName: 'camstead.phone_hub',
    accessibility: KeychainAccessibility.first_unlock_this_device,
    usesDataProtectionKeychain: false,
  );
}

/// Android: the key is wrapped by an AES key the Keystore keeps (and never
/// lets out), in the app's no-backup folder (`MainActivity.kt`,
/// `hub/HubKey.kt`). The hub's service reads it there at boot, with no Dart.
class AndroidHubKeyVault implements HubKeyVault {
  static const _channel = MethodChannel('camstead/hub_key');

  @override
  Future<Uint8List?> read() => _channel.invokeMethod<Uint8List>('read');

  @override
  Future<Uint8List> keep(Uint8List key) async =>
      (await _channel.invokeMethod<Uint8List>('keep', key))!;
}

/// Tests: a vault in memory.
class MemoryHubKeyVault implements HubKeyVault {
  MemoryHubKeyVault([this.key]);

  Uint8List? key;
  int reads = 0;
  int keeps = 0;

  /// Set to make the next reads fail (secure storage out of reach).
  Exception? failReads;

  @override
  Future<Uint8List?> read() async {
    reads++;
    final f = failReads;
    if (f != null) throw f;
    return key;
  }

  @override
  Future<Uint8List> keep(Uint8List key) async {
    keeps++;
    return this.key ??= key;
  }
}
