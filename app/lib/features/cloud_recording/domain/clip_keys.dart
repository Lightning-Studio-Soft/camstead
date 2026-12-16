import 'dart:convert';
import 'dart:math';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/features/homes/domain/homes_crypto.dart';
import 'package:cryptography/cryptography.dart';
import 'package:equatable/equatable.dart';

/// One X25519 key pair of the account's keyring (contracts/recording.md →
/// Encrypted with your key → Keys, ADR 0035). Made on the phone; the cloud
/// only ever gets [publicKey].
class ClipKeyPair extends Equatable {
  const ClipKeyPair._({
    required this.keyId,
    required this.publicKey,
    required this.seed,
  });

  /// A new pair from 32 fresh random bytes.
  static Future<ClipKeyPair> generate([Random? random]) {
    final r = random ?? Random.secure();
    return fromSeedBytes([for (var i = 0; i < 32; i++) r.nextInt(256)]);
  }

  /// The pair of a raw 32-byte private key. The seed is kept as given: X25519
  /// clamps it when it's used, as the hub does.
  static Future<ClipKeyPair> fromSeedBytes(List<int> seed) async {
    if (seed.length != 32) {
      throw ArgumentError.value(seed.length, 'seed', 'must be 32 bytes');
    }
    final pair = await X25519().newKeyPairFromSeed(seed);
    final public = (await pair.extractPublicKey()).bytes;
    return ClipKeyPair._(
      keyId: await keyIdOf(public),
      publicKey: DeviceIdentity.b64(public),
      seed: DeviceIdentity.b64(seed),
    );
  }

  /// From a base64url seed; null when it isn't one.
  static Future<ClipKeyPair?> fromSeed(String seed) async {
    final bytes = _unb64(seed);
    if (bytes == null || bytes.length != 32) return null;
    return await fromSeedBytes(bytes);
  }

  /// base64url (no padding) of the first 16 bytes of SHA-256(the raw public
  /// key).
  static Future<String> keyIdOf(List<int> publicKey) async {
    final digest = await Sha256().hash(publicKey);
    return DeviceIdentity.b64(digest.bytes.sublist(0, 16));
  }

  final String keyId;

  /// The raw public key, base64url.
  final String publicKey;

  /// The raw private key, base64url. A secret: never logged, never sent
  /// anywhere but the hub inside this app.
  final String seed;

  @override
  String toString() => 'ClipKeyPair($keyId)';

  @override
  List<Object?> get props => [keyId, publicKey, seed];
}

/// Every key the account made, oldest first; the last is current: what new
/// clips are sealed with. Old keys stay so older clips keep opening.
class ClipKeyring extends Equatable {
  ClipKeyring(Iterable<ClipKeyPair> keys) : keys = List.unmodifiable(keys) {
    if (this.keys.isEmpty) throw ArgumentError('a keyring has a key');
  }

  final List<ClipKeyPair> keys;

  /// The first line of a key file.
  static const header = 'camstead-clip-keys-v1';

  /// The longest key file read (the cloud keeps 64 KiB, sealed).
  static const int maxFileLength = 48 * 1024;

  ClipKeyPair get current => keys.last;

  bool has(String keyId) => keys.any((k) => k.keyId == keyId);

  ClipKeyPair? key(String keyId) =>
      keys.where((k) => k.keyId == keyId).firstOrNull;

  /// [key] becomes current (rotation).
  ClipKeyring add(ClipKeyPair key) =>
      ClipKeyring([...keys.where((k) => k.keyId != key.keyId), key]);

  /// The key [keyId] becomes current, when it's here.
  ClipKeyring withCurrent(String keyId) {
    final k = key(keyId);
    return k == null ? this : add(k);
  }

  /// The keys of [other] this ring doesn't have, by key id.
  int newIn(ClipKeyring other) => other.keys.where((k) => !has(k.keyId)).length;

  /// Merged by key id: [other]'s new keys go in before the current one, so
  /// the current key stays current.
  ClipKeyring merge(ClipKeyring other) {
    final extra = other.keys.where((k) => !has(k.keyId));
    if (extra.isEmpty) return this;
    return ClipKeyring([...keys.take(keys.length - 1), ...extra, current]);
  }

  /// [mine] merged with [other] (or [other] when this phone has none).
  static ClipKeyring merged(ClipKeyring? mine, ClipKeyring other) =>
      mine?.merge(other) ?? other;

  /// The key file (what "Save key file" shares): the header, then one
  /// `<keyId> <seed>` line per key, oldest first.
  String toKeyFile() =>
      [header, for (final k in keys) '${k.keyId} ${k.seed}', ''].join('\n');

  /// Reads a key file (pasted or opened). Blank lines, `\r` and spaces
  /// around a line don't matter; a line whose seed doesn't give its key id
  /// makes the whole file wrong. Null when it isn't a key file.
  static Future<ClipKeyring?> parse(String text) async {
    if (text.length > maxFileLength) return null;
    final lines = const LineSplitter()
        .convert(text)
        .map((l) => l.trim())
        .where((l) => l.isNotEmpty)
        .toList();
    if (lines.isEmpty || lines.first != header) return null;
    final keys = <ClipKeyPair>[];
    for (final line in lines.skip(1)) {
      final parts = line.split(RegExp(r'\s+'));
      if (parts.length != 2) return null;
      final pair = await ClipKeyPair.fromSeed(parts[1]);
      if (pair == null || pair.keyId != parts[0]) return null;
      keys
        ..removeWhere((k) => k.keyId == pair.keyId)
        ..add(pair);
    }
    return keys.isEmpty ? null : ClipKeyring(keys);
  }

  /// What the hub inside the app gets (`PUT /v1/cloud-recording/keys`).
  CloudRecordingKeys toHub() => CloudRecordingKeys([
    for (final k in keys) CloudRecordingKey(keyId: k.keyId, seed: k.seed),
  ]);

  @override
  String toString() => 'ClipKeyring(${keys.map((k) => k.keyId).join(', ')})';

  @override
  List<Object?> get props => [keys];
}

/// The key the cloud's copy of the keyring is sealed with:
/// `K = HKDF-SHA256(ikm = the recovery code's 32 characters, upper case,
/// salt = empty, info = "camstead-clip-keys-v1" || accountId)`, and
/// ChaCha20-Poly1305 with a random 12-byte nonce. The cloud can't open it;
/// a phone with the code (iCloud Keychain, or typed) can.
class ClipKeysSeal {
  const ClipKeysSeal._(this._key, this.id);

  static Future<ClipKeysSeal> derive(
    RecoveryCode code,
    String accountId,
  ) async {
    final k = await Hkdf(hmac: Hmac.sha256(), outputLength: 32).deriveKey(
      secretKey: SecretKey(utf8.encode(code.plain)),
      nonce: const <int>[],
      info: utf8.encode('${ClipKeyring.header}$accountId'),
    );
    final bytes = await k.extractBytes();
    final digest = await Sha256().hash(bytes);
    return ClipKeysSeal._(
      bytes,
      DeviceIdentity.b64(digest.bytes.sublist(0, 16)),
    );
  }

  final List<int> _key;

  /// `codeKeyId`: base64url of the first 16 bytes of SHA-256(K), so a phone
  /// can tell whether its code opens the cloud's copy.
  final String id;

  /// base64url(nonce || ciphertext || tag) of [keyFile].
  Future<String> seal(String keyFile, [Random? random]) async {
    final r = random ?? Random.secure();
    final nonce = [for (var i = 0; i < 12; i++) r.nextInt(256)];
    final box = await Chacha20.poly1305Aead().encrypt(
      utf8.encode(keyFile),
      secretKey: SecretKey(_key),
      nonce: nonce,
    );
    return DeviceIdentity.b64([...nonce, ...box.cipherText, ...box.mac.bytes]);
  }

  /// The key file inside [sealed]; null when this code doesn't open it.
  Future<String?> open(String sealed) async {
    try {
      final bytes = _unb64(sealed);
      if (bytes == null || bytes.length < 12 + 16) return null;
      final plain = await Chacha20.poly1305Aead().decrypt(
        SecretBox(
          bytes.sublist(12, bytes.length - 16),
          nonce: bytes.sublist(0, 12),
          mac: Mac(bytes.sublist(bytes.length - 16)),
        ),
        secretKey: SecretKey(_key),
      );
      return utf8.decode(plain);
    } on Object {
      return null;
    }
  }

  @override
  String toString() => 'ClipKeysSeal($id)';
}

/// base64url with or without padding; null when it isn't.
List<int>? _unb64(String s) {
  if (!RegExp(r'^[A-Za-z0-9_-]*={0,2}$').hasMatch(s)) return null;
  try {
    return DeviceIdentity.unb64(s.replaceAll('=', ''));
  } on FormatException {
    return null;
  }
}
