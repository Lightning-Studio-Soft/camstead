import 'dart:convert';
import 'dart:math';

import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/features/lock/data/biometrics.dart';
import 'package:camstead/features/lock/data/lock_store.dart';
import 'package:camstead/features/lock/domain/lock_policy.dart';
import 'package:camstead/features/lock/domain/lock_secret.dart';
import 'package:camstead/features/lock/domain/lock_settings.dart';
import 'package:camstead/features/lock/presentation/widgets/biometric_labels.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:local_auth/local_auth.dart';

import 'lock_fakes.dart';

/// Cheap Argon2id for tests: same code path, little memory.
const _tiny = KdfParams(memoryKiB: 64, iterations: 1, parallelism: 1);

void main() {
  group('LockSecrets (Argon2id)', () {
    final secrets = LockSecrets(
      hasher: const Argon2idHasher(inIsolate: false),
      random: Random(7),
      params: _tiny,
    );

    test('a PIN verifies; another PIN does not', () async {
      final c = await secrets.create(LockMethod.pin, '2580');
      expect(c.method, LockMethod.pin);
      expect(c.length, 4);
      expect(c.salt, hasLength(16));
      expect(c.hash, hasLength(32));
      expect(await secrets.verify(c, '2580'), isTrue);
      expect(await secrets.verify(c, '2581'), isFalse);
      expect(await secrets.verify(c, '25800'), isFalse);
    });

    test('the same PIN twice gets different salts and hashes', () async {
      final a = await secrets.create(LockMethod.pin, '123456');
      final b = await secrets.create(LockMethod.pin, '123456');
      expect(a.salt, isNot(b.salt));
      expect(a.hash, isNot(b.hash));
    });

    test('a pattern never matches a PIN with the same digits', () async {
      final pattern = await secrets.create(LockMethod.pattern, '0124');
      final pin = LockCredential(
        method: LockMethod.pin,
        length: 4,
        params: pattern.params,
        salt: pattern.salt,
        hash: pattern.hash,
      );
      expect(await secrets.verify(pattern, '0124'), isTrue);
      expect(await secrets.verify(pin, '0124'), isFalse);
    });

    test('stored as JSON with its parameters, never printed', () async {
      final c = await secrets.create(LockMethod.pattern, '0476');
      final json = jsonDecode(jsonEncode(c.toJson())) as Map<String, dynamic>;
      expect(json['kdf'], 'argon2id');
      expect(json['m'], 64);
      expect(LockCredential.fromJson(json), c);
      expect(c.toString(), 'LockCredential(pattern, 4)');
      expect(c.toString(), isNot(contains(json['hash'])));
    });

    test('the recommended cost runs in a background isolate', () async {
      expect(KdfParams.recommended.memoryKiB, 19 * 1024);
      expect(KdfParams.recommended.iterations, 2);
      final real = LockSecrets(hasher: const Argon2idHasher());
      final c = await real.create(LockMethod.pin, '0000');
      expect(c.params, KdfParams.recommended);
      expect(await real.verify(c, '0000'), isTrue);
    });

    test('refuses what it can not store', () async {
      expect(() => secrets.create(LockMethod.pin, '123'), throwsArgumentError);
      expect(LockSecrets.isValidPin('1234'), isTrue);
      expect(LockSecrets.isValidPin('123456'), isTrue);
      expect(LockSecrets.isValidPin('1234567'), isFalse);
      expect(LockSecrets.isValidPin('12a4'), isFalse);
      expect(LockSecrets.isValidPattern('0124'), isTrue);
      expect(LockSecrets.isValidPattern('012'), isFalse);
      expect(LockSecrets.isValidPattern('0120'), isFalse, reason: 'repeat');
      expect(LockSecrets.isValidPattern('0129'), isFalse, reason: 'no dot 9');
    });

    test('compares in constant time over the whole hash', () {
      expect(constantTimeEquals([1, 2, 3], [1, 2, 3]), isTrue);
      expect(constantTimeEquals([1, 2, 3], [1, 2, 4]), isFalse);
      expect(constantTimeEquals([1, 2], [1, 2, 3]), isFalse);
    });
  });

  group('LockPolicy', () {
    test('locks on return once the chosen time has passed', () {
      for (final a in LockAfter.values) {
        expect(LockPolicy.lockOnReturn(a.duration, a), isTrue, reason: a.name);
        if (a.duration > Duration.zero) {
          expect(
            LockPolicy.lockOnReturn(a.duration - const Duration(seconds: 1), a),
            isFalse,
            reason: a.name,
          );
        }
      }
      expect(
        LockPolicy.lockOnReturn(Duration.zero, LockAfter.immediately),
        isTrue,
      );
      expect(
        LockPolicy.lockOnReturn(const Duration(seconds: -5), LockAfter.oneHour),
        isTrue,
        reason: 'a clock set back counts as long enough',
      );
    });

    test('waits after the fifth wrong attempt, doubling, at most an hour', () {
      expect(
        [for (var f = 0; f <= 13; f++) LockPolicy.waitAfter(f).inSeconds],
        [0, 0, 0, 0, 0, 30, 60, 120, 240, 480, 960, 1920, 3600, 3600],
      );
      expect(LockPolicy.waitAfter(1000), LockPolicy.maxWait);
    });
  });

  group('LockAttempts', () {
    final t0 = DateTime.utc(2026, 10, 9, 12);

    test('counts down the wait', () {
      var a = const LockAttempts();
      for (var i = 0; i < 4; i++) {
        a = a.failed(t0);
      }
      expect(a.waiting(t0), isFalse);
      a = a.failed(t0);
      expect(a.failures, 5);
      expect(a.remaining(t0), const Duration(seconds: 30));
      expect(a.remaining(t0.add(const Duration(seconds: 29))).inSeconds, 1);
      expect(a.waiting(t0.add(const Duration(seconds: 30))), isFalse);
      a = a.failed(t0.add(const Duration(seconds: 30)));
      expect(
        a.remaining(t0.add(const Duration(seconds: 30))),
        const Duration(seconds: 60),
      );
    });

    test('a clock set back never makes the wait longer than one wait', () {
      final a = const LockAttempts(failures: 4).failed(t0);
      final earlier = t0.subtract(const Duration(hours: 3));
      expect(a.remaining(earlier), const Duration(seconds: 30));
      expect(
        a.normalized(earlier).until,
        earlier.add(const Duration(seconds: 30)),
      );
      expect(a.normalized(t0), a);
    });

    test('round-trips through JSON', () {
      final a = const LockAttempts(failures: 6).failed(t0);
      expect(LockAttempts.fromJson(a.toJson()), a);
      expect(LockAttempts.fromJson(const {}), const LockAttempts());
    });
  });

  group('LockStore', () {
    test(
      'settings in prefs, the hash and attempts in secure storage',
      () async {
        final rig = await LockRig.create();
        final store = rig.store;
        expect(await store.settings(), const LockSettings());
        const s = LockSettings(
          enabled: true,
          biometrics: true,
          lockAfter: LockAfter.fifteenMinutes,
          hideInSwitcher: true,
          hidePictures: false,
        );
        await store.saveSettings(s);
        expect(await store.settings(), s);
        expect(rig.prefs.getString(LockStore.settingsKey), contains('fifteen'));
        expect(rig.secrets.values[hideLockScreenPicturesKey], 'false');
        final c = await LockSecrets(hasher: rig.hasher)
            .create(LockMethod.pin, '1234');
        await store.saveCredential(c);
        expect(await store.credential(), c);
        expect(rig.prefs.getString(LockStore.credentialKey), isNull);
        await store.clearSecret();
        expect(await store.credential(), isNull);
      },
    );

    test('pictures stay hidden on the lock screen unless turned off', () async {
      final rig = await LockRig.create();
      expect((await rig.store.settings()).hidePictures, isTrue);
      rig.secrets.values[hideLockScreenPicturesKey] = 'garbage';
      expect((await rig.store.settings()).hidePictures, isTrue);
    });

    test('unreadable values fall back to the lock being off', () async {
      final rig = await LockRig.create(prefs: {LockStore.settingsKey: '{nope'});
      rig.secrets.values[LockStore.credentialKey] = '[]';
      rig.secrets.values[LockStore.attemptsKey] = 'x';
      expect(await rig.store.settings(), const LockSettings());
      expect(await rig.store.credential(), isNull);
      expect(await rig.store.attempts(), const LockAttempts());
    });
  });

  test('LockSettings JSON keeps everything but lock-screen pictures', () {
    const s = LockSettings(
      enabled: true,
      lockAfter: LockAfter.immediately,
      hideInSwitcher: true,
      hidePictures: false,
    );
    final back = LockSettings.fromJson(s.toJson());
    expect(back, s.copyWith(hidePictures: true));
    expect(
      LockSettings.fromJson(const {'lockAfter': 'never'}).lockAfter,
      LockAfter.oneMinute,
    );
  });

  test('biometrics are named after what the phone has', () {
    const ios = TargetPlatform.iOS;
    const android = TargetPlatform.android;
    BiometricKind? kind(List<BiometricType> t, TargetPlatform p) =>
        LocalAuthBiometrics.kindOf(t, p);
    expect(kind([BiometricType.face], ios), BiometricKind.faceId);
    expect(kind([BiometricType.fingerprint], ios), BiometricKind.touchId);
    expect(
      kind([BiometricType.fingerprint], android),
      BiometricKind.fingerprint,
    );
    expect(kind([BiometricType.face], android), BiometricKind.face);
    expect(kind([BiometricType.strong], android), BiometricKind.other);
    expect(
      kind([BiometricType.face, BiometricType.fingerprint], android),
      BiometricKind.other,
    );
    expect(kind([], android), isNull);
  });

  test('the wait reads as minutes and seconds, rounded up', () {
    expect(formatWait(const Duration(seconds: 30)), '0:30');
    expect(formatWait(const Duration(milliseconds: 29001)), '0:30');
    expect(formatWait(const Duration(minutes: 2)), '2:00');
    expect(formatWait(const Duration(hours: 1)), '60:00');
  });
}
