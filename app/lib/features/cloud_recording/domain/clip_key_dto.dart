import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// "Encrypted with your key" on the account's side (contracts/recording.md
/// → Encrypted with your key, ADR 0035). The same shapes as Rust's
/// `camstead_core::recording` (`ClipKey`, `ClipKeys`, `ClipKeyRequest`,
/// `ClipKeysRequest`); `fixtures/recording/clip_key.json` and
/// `clip_keys.json`.

/// `GET`/`PUT /v1/recording/clip-key`: the public key the ingest seals each
/// camera upload with. No answer (404) while encryption is off.
class ClipKey extends Equatable {
  const ClipKey({
    required this.keyId,
    required this.publicKey,
    required this.setAt,
  });

  factory ClipKey.fromJson(Json j) => ClipKey(
    keyId: j['keyId'] as String,
    publicKey: j['publicKey'] as String,
    setAt: parseTime(j['setAt']),
  );

  final String keyId;
  final String publicKey;
  final DateTime setAt;

  Json toJson() => {
    'keyId': keyId,
    'publicKey': publicKey,
    'setAt': formatTime(setAt),
  };

  @override
  List<Object?> get props => [keyId, publicKey, setAt];
}

/// `PUT /v1/recording/clip-key`.
class ClipKeyRequest extends Equatable {
  const ClipKeyRequest({required this.publicKey});

  factory ClipKeyRequest.fromJson(Json j) =>
      ClipKeyRequest(publicKey: j['publicKey'] as String);

  final String publicKey;

  Json toJson() => {'publicKey': publicKey};

  @override
  List<Object?> get props => [publicKey];
}

/// `GET /v1/recording/clip-keys`: the keyring, sealed on the phone with the
/// recovery code's key. The cloud can't read it.
class ClipKeys extends Equatable {
  const ClipKeys({
    required this.sealed,
    required this.codeKeyId,
    required this.updatedAt,
  });

  factory ClipKeys.fromJson(Json j) => ClipKeys(
    sealed: j['sealed'] as String,
    codeKeyId: j['codeKeyId'] as String,
    updatedAt: parseTime(j['updatedAt']),
  );

  final String sealed;

  /// Which recovery code opens it (`ClipKeysSeal.id`).
  final String codeKeyId;
  final DateTime updatedAt;

  Json toJson() => {
    'sealed': sealed,
    'codeKeyId': codeKeyId,
    'updatedAt': formatTime(updatedAt),
  };

  @override
  String toString() => 'ClipKeys($codeKeyId, $updatedAt)';

  @override
  List<Object?> get props => [sealed, codeKeyId, updatedAt];
}

/// `PUT /v1/recording/clip-keys` (64 KiB at most).
class ClipKeysRequest extends Equatable {
  const ClipKeysRequest({required this.sealed, required this.codeKeyId});

  factory ClipKeysRequest.fromJson(Json j) => ClipKeysRequest(
    sealed: j['sealed'] as String,
    codeKeyId: j['codeKeyId'] as String,
  );

  final String sealed;
  final String codeKeyId;

  Json toJson() => {'sealed': sealed, 'codeKeyId': codeKeyId};

  @override
  String toString() => 'ClipKeysRequest($codeKeyId)';

  @override
  List<Object?> get props => [sealed, codeKeyId];
}
