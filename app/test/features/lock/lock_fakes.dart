import 'dart:async';

import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/lock/data/biometrics.dart';
import 'package:camstead/features/lock/data/lock_store.dart';
import 'package:camstead/features/lock/data/screen_privacy.dart';
import 'package:camstead/features/lock/domain/lock_secret.dart';
import 'package:camstead/features/lock/domain/lock_settings.dart';
import 'package:camstead/features/lock/presentation/cubit/app_lock_cubit.dart';
import 'package:clock/clock.dart';
import 'package:crypto/crypto.dart';
import 'package:shared_preferences/shared_preferences.dart';

/// SHA-256(salt ‖ secret): instant, so widget tests (fake async) can check
/// PINs. The real Argon2id is tested on its own.
class FakeHasher implements LockHasher {
  int calls = 0;

  @override
  Future<List<int>> derive(
    List<int> secret,
    List<int> salt,
    KdfParams params,
  ) async {
    calls++;
    return sha256.convert([...salt, ...secret]).bytes;
  }
}

class FakeBiometrics implements Biometrics {
  FakeBiometrics({this.kind = BiometricKind.faceId});

  BiometricKind? kind;

  /// Answers in order; [BiometricResult.failed] once empty.
  final results = <BiometricResult>[];
  final reasons = <String>[];

  /// When set, the prompt waits for it (to look at the screen meanwhile).
  Completer<BiometricResult>? pending;
  int get prompts => reasons.length;

  @override
  Future<BiometricKind?> available() async => kind;

  @override
  Future<BiometricResult> authenticate(String reason) async {
    reasons.add(reason);
    final p = pending;
    if (p != null) return await p.future;
    return results.isEmpty ? BiometricResult.failed : results.removeAt(0);
  }
}

class FakePrivacy implements ScreenPrivacy {
  final calls = <bool>[];

  @override
  Future<void> setSecure({required bool on}) async => calls.add(on);
}

/// A clock tests move by hand.
class TestClock {
  TestClock(this.now);
  DateTime now;
  Clock get clock => Clock(() => now);
  void advance(Duration d) => now = now.add(d);
}

/// Everything an [AppLockCubit] stands on, in memory. Build several cubits
/// from one rig to act out restarts.
class LockRig {
  LockRig._(this.prefs, this.secrets, this.clock);

  static Future<LockRig> create({
    Map<String, Object> prefs = const {},
    DateTime? now,
  }) async {
    SharedPreferences.setMockInitialValues(prefs);
    return LockRig._(
      await LocalPrefs.open(),
      MemorySecretStore(),
      TestClock(now ?? DateTime.utc(2026, 10, 9, 12)),
    );
  }

  final LocalPrefs prefs;
  final MemorySecretStore secrets;
  final TestClock clock;
  final hasher = FakeHasher();
  final biometrics = FakeBiometrics();
  final privacy = FakePrivacy();
  int forgotten = 0;
  bool hasHubs = false;

  LockStore get store => LockStore(secrets: secrets, prefs: prefs);

  AppLockCubit cubit() => AppLockCubit(
    store: store,
    secrets: LockSecrets(hasher: hasher),
    biometrics: biometrics,
    privacy: privacy,
    clock: clock.clock,
    forgetHubs: () async => forgotten++,
    hasHubs: () => hasHubs,
  );

  /// A cubit with the lock on after a cold start: locked. PIN 1234 or the
  /// pattern 0-1-2-5-8 (a Γ mirrored).
  Future<AppLockCubit> locked({
    LockMethod method = LockMethod.pin,
    String? secret,
    bool biometrics = false,
  }) async {
    final setup = cubit();
    await setup.load();
    await setup.enable(
      method,
      secret ?? (method == LockMethod.pin ? '1234' : '01258'),
    );
    if (biometrics) {
      biometricsOnce(BiometricResult.success);
      await setup.refreshBiometrics();
      await setup.setBiometrics(on: true);
      this.biometrics.reasons.clear();
    }
    await setup.close();
    final c = cubit();
    await c.load();
    return c;
  }

  void biometricsOnce(BiometricResult r) => biometrics.results.add(r);
}
