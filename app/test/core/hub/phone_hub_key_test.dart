import 'dart:convert';
import 'dart:math';

import 'package:camstead/core/hub/phone_hub_key.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:flutter/services.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import 'package:flutter_test/flutter_test.dart';

/// The phone hub's key (ADR 0044): made once, kept in secure storage, the
/// same one every start after; never replaced while it's only out of reach.
void main() {
  test('the first start makes a 256-bit key and keeps it', () async {
    final vault = MemoryHubKeyVault();
    final key = await PhoneHubKey(vault: vault, random: Random(1)).obtain();
    expect(key, hasLength(PhoneHubKey.length));
    expect(vault.key, key);
    expect(key.toSet().length, greaterThan(8), reason: 'not a constant');
    expect(vault.keeps, 1);
  });

  test('later starts, and another app run, use the kept key', () async {
    final vault = MemoryHubKeyVault();
    final first = await PhoneHubKey(vault: vault, random: Random(1)).obtain();
    // A new run of the app: another PhoneHubKey, another random stream.
    final again = PhoneHubKey(vault: vault, random: Random(99));
    expect(await again.obtain(), first);
    expect(await again.obtain(), first);
    expect(vault.keeps, 1, reason: 'nothing kept after the first');
  });

  test('two starts at once make one key', () async {
    final vault = MemoryHubKeyVault();
    final k = PhoneHubKey(vault: vault, random: Random(3));
    final both = await Future.wait([k.obtain(), k.obtain()]);
    expect(both[0], both[1]);
    expect(vault.reads, 1);
  });

  test('a key kept meanwhile wins over the one just made', () async {
    final kept = Uint8List.fromList(List.filled(32, 7));
    final vault = _LateVault(kept);
    expect(await PhoneHubKey(vault: vault, random: Random(1)).obtain(), kept);
  });

  test('storage out of reach is an error, never a new key', () async {
    final kept = Uint8List.fromList(List.filled(32, 5));
    final vault = MemoryHubKeyVault(kept)
      ..failReads = PlatformException(code: 'hub_key');
    final k = PhoneHubKey(vault: vault, random: Random(1));
    await expectLater(k.obtain(), throwsA(isA<PlatformException>()));
    expect(vault.keeps, 0);
    expect(vault.key, kept, reason: 'the key is untouched');
    // Once it's back, the same key (the failure isn't remembered).
    vault.failReads = null;
    expect(await k.obtain(), kept);
  });

  test('the hub reads it as base64url without padding', () {
    final key = Uint8List.fromList(List.filled(32, 7));
    final encoded = PhoneHubKey.encode(key);
    expect(encoded, 'BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc');
    expect(encoded.contains('='), isFalse);
  });

  group('iOS Keychain', () {
    setUp(() => FlutterSecureStorage.setMockInitialValues({}));

    test('keeps one item and reads it back', () async {
      final vault = KeychainHubKeyVault();
      expect(await vault.read(), isNull);
      final key = await PhoneHubKey(vault: vault, random: Random(2)).obtain();
      expect(await vault.read(), key);
      final other = Uint8List.fromList(List.filled(32, 1));
      expect(await vault.keep(other), key, reason: 'never replaced');
    });

    test('a damaged item reads as none and is replaced', () async {
      FlutterSecureStorage.setMockInitialValues({'key': 'not base64!'});
      expect(await KeychainHubKeyVault().read(), isNull);
      FlutterSecureStorage.setMockInitialValues({
        'key': base64Url.encode([1, 2, 3]),
      });
      final vault = KeychainHubKeyVault();
      expect(await vault.read(), isNull, reason: 'too short');
      final key = await PhoneHubKey(vault: vault, random: Random(4)).obtain();
      expect(await vault.read(), key);
    });

    test('this device only, after the first unlock, never synced', () {
      const o = KeychainHubKeyVault.options;
      final params = o.toMap();
      expect(params['accessibility'], 'first_unlock_this_device');
      expect(params['synchronizable'], 'false');
      expect(params['accountName'], 'camstead.phone_hub');
    });
  });

  // The desktop hub (ADR 0109): the computer's own secure storage, chosen
  // by what PlatformCaps says the OS is.
  group('the vault on each OS', () {
    test('Android, iOS, a Mac, Windows and Linux', () {
      HubKeyVault on(AppOs os) =>
          PhoneHubKey.platformVault(PlatformCaps(os, native: false));
      expect(on(AppOs.android), isA<AndroidHubKeyVault>());
      expect(on(AppOs.ios), isA<KeychainHubKeyVault>());
      expect(on(AppOs.macos), isA<KeychainHubKeyVault>());
      for (final os in [AppOs.windows, AppOs.linux]) {
        final v = on(os);
        expect(v, isA<SecureStorageHubKeyVault>());
        expect(v, isNot(isA<KeychainHubKeyVault>()));
        expect((v as SecureStorageHubKeyVault).item, 'camstead.phone_hub.key');
      }
    });

    test('a Mac: the login keychain, this device only, never synced', () {
      final params = KeychainHubKeyVault.macOptions.toMap();
      expect(params['accountName'], 'camstead.phone_hub');
      expect(params['accessibility'], 'first_unlock_this_device');
      expect(params['synchronizable'], 'false');
      // The data protection keychain needs a provisioning profile a direct
      // download doesn't have (ADR 0109).
      expect(params['usesDataProtectionKeychain'], 'false');
    });

    test('Windows and Linux: its own item, beside the app secrets', () async {
      FlutterSecureStorage.setMockInitialValues({'hub.h1.token': 't'});
      final vault = SecureStorageHubKeyVault.desktop();
      final key = await PhoneHubKey(vault: vault, random: Random(3)).obtain();
      expect(await vault.read(), key);
      final all = await const FlutterSecureStorage().readAll();
      expect(all.keys, containsAll(['hub.h1.token', 'camstead.phone_hub.key']));
    });
  });
}

/// A vault where another start kept a key between this start's read and
/// its keep.
class _LateVault implements HubKeyVault {
  _LateVault(this.kept);
  final Uint8List kept;

  @override
  Future<Uint8List?> read() async => null;

  @override
  Future<Uint8List> keep(Uint8List key) async => kept;
}
