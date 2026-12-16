import 'dart:convert';
import 'dart:isolate';
import 'dart:math';

import 'package:camstead/features/lock/domain/lock_settings.dart';
import 'package:cryptography/cryptography.dart';
import 'package:equatable/equatable.dart';

/// Argon2id cost. [recommended] is OWASP's first Argon2id configuration
/// (19 MiB, 2 passes, 1 lane): about 0.2 s in AOT on a desktop core and
/// well under a second on a phone, in a background isolate. A 4-digit PIN
/// is still only 10 000 guesses, so the hash protects a PIN copied out of
/// secure storage; the lock screen's back-off protects the phone in hand.
class KdfParams extends Equatable {
  const KdfParams({
    required this.memoryKiB,
    required this.iterations,
    required this.parallelism,
  });

  static const recommended = KdfParams(
    memoryKiB: 19 * 1024,
    iterations: 2,
    parallelism: 1,
  );

  final int memoryKiB;
  final int iterations;
  final int parallelism;

  @override
  List<Object?> get props => [memoryKiB, iterations, parallelism];
}

/// A PIN or pattern as stored: Argon2id(secret, salt) with its parameters,
/// so they can be raised later without locking anyone out. Never logged.
class LockCredential extends Equatable {
  const LockCredential({
    required this.method,
    required this.length,
    required this.params,
    required this.salt,
    required this.hash,
  });

  factory LockCredential.fromJson(Map<String, dynamic> j) => LockCredential(
    method: LockMethod.values.byName(j['method'] as String),
    length: j['length'] as int,
    params: KdfParams(
      memoryKiB: j['m'] as int,
      iterations: j['t'] as int,
      parallelism: j['p'] as int,
    ),
    salt: base64Decode(j['salt'] as String),
    hash: base64Decode(j['hash'] as String),
  );

  final LockMethod method;

  /// Digits in the PIN or dots in the pattern (the pad shows that many).
  final int length;
  final KdfParams params;
  final List<int> salt;
  final List<int> hash;

  Map<String, dynamic> toJson() => {
    'v': 1,
    'kdf': 'argon2id',
    'method': method.name,
    'length': length,
    'm': params.memoryKiB,
    't': params.iterations,
    'p': params.parallelism,
    'salt': base64Encode(salt),
    'hash': base64Encode(hash),
  };

  @override
  List<Object?> get props => [method, length, params, salt, hash];

  /// Never print the hash or salt.
  @override
  String toString() => 'LockCredential(${method.name}, $length)';
}

/// Derives the stored hash. Behind an interface so widget tests (fake
/// async) can use a cheap one.
abstract interface class LockHasher {
  Future<List<int>> derive(List<int> secret, List<int> salt, KdfParams params);
}

/// Argon2id from `package:cryptography`, in a background isolate so the
/// pad keeps animating while it runs.
class Argon2idHasher implements LockHasher {
  const Argon2idHasher({this.inIsolate = true});
  final bool inIsolate;

  @override
  Future<List<int>> derive(List<int> secret, List<int> salt, KdfParams params) {
    Future<List<int>> run() async {
      final key = await Argon2id(
        parallelism: params.parallelism,
        memory: params.memoryKiB,
        iterations: params.iterations,
        hashLength: 32,
      ).deriveKey(secretKey: SecretKey(secret), nonce: salt);
      return await key.extractBytes();
    }

    return inIsolate ? Isolate.run(run) : run();
  }
}

/// Creates and checks PIN / pattern credentials.
class LockSecrets {
  LockSecrets({
    required this.hasher,
    Random? random,
    this.params = KdfParams.recommended,
  }) : _random = random ?? Random.secure();

  final LockHasher hasher;
  final KdfParams params;
  final Random _random;

  static const minPin = 4;
  static const maxPin = 6;
  static const minPatternDots = 4;
  static final _pin = RegExp(r'^\d+$');

  /// 4–6 digits.
  static bool isValidPin(String s) =>
      s.length >= minPin && s.length <= maxPin && _pin.hasMatch(s);

  /// At least 4 dots of the 3×3 grid ("0"…"8"), none twice.
  static bool isValidPattern(String s) =>
      s.length >= minPatternDots &&
      s.length <= 9 &&
      RegExp(r'^[0-8]+$').hasMatch(s) &&
      s.split('').toSet().length == s.length;

  static bool isValid(LockMethod method, String s) => switch (method) {
    LockMethod.pin => isValidPin(s),
    LockMethod.pattern => isValidPattern(s),
  };

  // The method is part of the hashed input, so a PIN never matches a
  // pattern with the same digits.
  static List<int> _input(LockMethod method, String secret) =>
      utf8.encode('camstead-lock:${method.name}:$secret');

  Future<LockCredential> create(LockMethod method, String secret) async {
    if (!isValid(method, secret)) {
      throw ArgumentError('not a valid ${method.name}');
    }
    final salt = List<int>.generate(16, (_) => _random.nextInt(256));
    final hash = await hasher.derive(_input(method, secret), salt, params);
    return LockCredential(
      method: method,
      length: secret.length,
      params: params,
      salt: salt,
      hash: hash,
    );
  }

  Future<bool> verify(LockCredential c, String secret) async {
    if (secret.length != c.length || !isValid(c.method, secret)) return false;
    final hash = await hasher.derive(
      _input(c.method, secret),
      c.salt,
      c.params,
    );
    return constantTimeEquals(hash, c.hash);
  }
}

/// Compares without stopping at the first difference.
bool constantTimeEquals(List<int> a, List<int> b) {
  if (a.length != b.length) return false;
  var diff = 0;
  for (var i = 0; i < a.length; i++) {
    diff |= a[i] ^ b[i];
  }
  return diff == 0;
}
