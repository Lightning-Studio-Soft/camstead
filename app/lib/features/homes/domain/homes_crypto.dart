import 'dart:convert';
import 'dart:math';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:cryptography/cryptography.dart';
import 'package:equatable/equatable.dart';

/// The account's recovery code (contracts/homes.md §4, ADR 0028): 160
/// random bits made on the owner's phone, shown as 32 Crockford base32
/// characters in 8 groups of 4. Each hub's backup key comes from it; the
/// cloud never sees either.
class RecoveryCode extends Equatable {
  RecoveryCode._(List<int> bytes) : bytes = List.unmodifiable(bytes);

  /// 20 fresh random bytes.
  factory RecoveryCode.generate([Random? random]) {
    final r = random ?? Random.secure();
    return RecoveryCode._([for (var i = 0; i < length; i++) r.nextInt(256)]);
  }

  /// From its 20 bytes.
  factory RecoveryCode.fromBytes(List<int> bytes) {
    if (bytes.length != length) {
      throw ArgumentError.value(bytes.length, 'bytes', 'must be 20');
    }
    return RecoveryCode._(bytes);
  }

  /// Bytes in a code.
  static const length = 20;

  /// Crockford's base32 alphabet (no I, L, O, U).
  static const alphabet = '0123456789ABCDEFGHJKMNPQRSTVWXYZ';

  /// Reads a typed or pasted code: case, spaces and `-` don't matter, `O`
  /// is `0`, `I` and `L` are `1`. Null when it isn't 32 valid characters.
  static RecoveryCode? tryParse(String raw) {
    final chars = raw
        .toUpperCase()
        .replaceAll(RegExp(r'[\s-]'), '')
        .replaceAll('O', '0')
        .replaceAll(RegExp('[IL]'), '1');
    if (chars.length != 32) return null;
    var n = BigInt.zero;
    for (final c in chars.split('')) {
      final v = alphabet.indexOf(c);
      if (v < 0) return null;
      n = (n << 5) | BigInt.from(v);
    }
    final bytes = List<int>.filled(length, 0);
    for (var i = length - 1; i >= 0; i--) {
      bytes[i] = (n & BigInt.from(0xff)).toInt();
      n = n >> 8;
    }
    return RecoveryCode._(bytes);
  }

  final List<int> bytes;

  /// The 32 characters, ungrouped.
  String get plain {
    var n = BigInt.zero;
    for (final b in bytes) {
      n = (n << 8) | BigInt.from(b);
    }
    final out = StringBuffer();
    for (var i = 31; i >= 0; i--) {
      out.write(alphabet[((n >> (5 * i)) & BigInt.from(31)).toInt()]);
    }
    return out.toString();
  }

  /// As shown: `ABCD-EFGH-…` (8 groups of 4).
  String get grouped {
    final p = plain;
    return [for (var i = 0; i < 32; i += 4) p.substring(i, i + 4)].join('-');
  }

  @override
  String toString() => 'RecoveryCode(<redacted>)';

  @override
  List<Object?> get props => [bytes];
}

/// A hub's backup key `K` and its id (§4).
class BackupKey extends Equatable {
  const BackupKey({required this.hubId, required this.key, required this.id});

  final String hubId;

  /// `K`, 32 bytes base64url: what the hub gets.
  final String key;

  /// The first 16 characters of `base64url(SHA-256(K))`.
  final String id;

  /// `K = HKDF-SHA256(code bytes, salt "camstead-backup-v1", info hubId)`.
  static Future<BackupKey> derive(RecoveryCode code, String hubId) async {
    final k = await Hkdf(hmac: Hmac.sha256(), outputLength: 32).deriveKey(
      secretKey: SecretKey(code.bytes),
      nonce: utf8.encode('camstead-backup-v1'),
      info: utf8.encode(hubId),
    );
    final bytes = await k.extractBytes();
    final digest = await Sha256().hash(bytes);
    return BackupKey(
      hubId: hubId,
      key: DeviceIdentity.b64(bytes),
      id: DeviceIdentity.b64(digest.bytes).substring(0, 16),
    );
  }

  /// Opens a sealed backup (the hub does this on restore; tests check the
  /// vector with it). Null when the key or the hub id is wrong.
  Future<List<int>?> open(String sealed) => _open(
    key: DeviceIdentity.unb64(key),
    sealed: sealed,
    aad: 'camstead-backup-v1:$hubId',
  );

  @override
  String toString() => 'BackupKey($hubId, $id)';

  @override
  List<Object?> get props => [hubId, key, id];
}

/// A hub's alert history key `H` (§6): the stream the cloud keeps its
/// sealed alerts under, and opening them.
class HistoryKey {
  const HistoryKey({required this.hubId, required this.key});

  final String hubId;

  /// `H`, base64url.
  final String key;

  /// The first 22 characters of
  /// `base64url(HMAC-SHA256(H, "camstead-history-stream-v1"))`.
  Future<String> stream() async {
    final mac = await Hmac.sha256().calculateMac(
      utf8.encode('camstead-history-stream-v1'),
      secretKey: SecretKey(DeviceIdentity.unb64(key)),
    );
    return DeviceIdentity.b64(mac.bytes).substring(0, 22);
  }

  /// The alert's push v1 plaintext, or null when it doesn't open (another
  /// hub's, tampered with).
  Future<Json?> open(String entryId, String sealed) async {
    final plain = await _open(
      key: DeviceIdentity.unb64(key),
      sealed: sealed,
      aad: 'camstead-history-v1:$hubId:$entryId',
    );
    if (plain == null) return null;
    try {
      return asJson(jsonDecode(utf8.decode(plain)));
    } on Object {
      return null;
    }
  }
}

/// `nonce(12) || ChaCha20-Poly1305(key, nonce, plaintext, aad)` with the tag
/// last.
Future<List<int>?> _open({
  required List<int> key,
  required String sealed,
  required String aad,
}) async {
  try {
    final bytes = DeviceIdentity.unb64(sealed);
    if (bytes.length < 12 + 16) return null;
    return await Chacha20.poly1305Aead().decrypt(
      SecretBox(
        bytes.sublist(12, bytes.length - 16),
        nonce: bytes.sublist(0, 12),
        mac: Mac(bytes.sublist(bytes.length - 16)),
      ),
      secretKey: SecretKey(key),
      aad: utf8.encode(aad),
    );
  } on Object {
    return null;
  }
}
