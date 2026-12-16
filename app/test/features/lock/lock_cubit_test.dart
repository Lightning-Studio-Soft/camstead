import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/features/lock/data/biometrics.dart';
import 'package:camstead/features/lock/data/lock_store.dart';
import 'package:camstead/features/lock/domain/lock_policy.dart';
import 'package:camstead/features/lock/domain/lock_settings.dart';
import 'package:camstead/features/lock/presentation/cubit/app_lock_cubit.dart';
import 'package:camstead/features/lock/presentation/cubit/lock_setup_cubit.dart';
import 'package:flutter/widgets.dart' show AppLifecycleState;
import 'package:flutter_test/flutter_test.dart';

import 'lock_fakes.dart';

void main() {
  late LockRig rig;
  setUp(() async => rig = await LockRig.create());

  group('AppLockCubit: cold start', () {
    blocTest<AppLockCubit, AppLockState>(
      'without a lock, the app opens',
      build: () => rig.cubit(),
      act: (c) => c.load(),
      expect: () => [const AppLockState(loaded: true)],
      verify: (_) => expect(rig.privacy.calls, isEmpty),
    );

    test('with the lock on, the app opens locked', () async {
      final c = await rig.locked();
      expect(c.state.locked, isTrue);
      expect(c.state.enabled, isTrue);
      expect(c.state.method, LockMethod.pin);
      expect(c.state.length, 4);
      expect(rig.privacy.calls.last, isTrue, reason: 'hidden in the switcher');
      await c.close();
    });

    test('a hash left from an earlier install is dropped', () async {
      final c = await rig.locked();
      await c.close();
      await rig.prefs.remove(LockStore.settingsKey);
      final fresh = rig.cubit();
      await fresh.load();
      expect(fresh.state.locked, isFalse);
      expect(fresh.state.enabled, isFalse);
      expect(await rig.store.credential(), isNull);
      await fresh.close();
    });

    test('tampered prefs with hubs present keep the app locked', () async {
      rig.hasHubs = true;
      final c = await rig.locked();
      await c.close();
      await rig.prefs.remove(LockStore.settingsKey);
      final restarted = rig.cubit();
      await restarted.load();
      expect(restarted.state.locked, isTrue);
      expect(restarted.state.enabled, isTrue);
      expect(await rig.store.credential(), isNotNull);
      await restarted.close();
    });

    test('settings that say on without a hash turn off', () async {
      await rig.store.saveSettings(const LockSettings(enabled: true));
      final c = rig.cubit();
      await c.load();
      expect(c.state.locked, isFalse);
      expect((await rig.store.settings()).enabled, isFalse);
      await c.close();
    });
  });

  group('AppLockCubit: background', () {
    Future<AppLockCubit> unlocked(LockAfter after) async {
      final c = await rig.locked();
      await c.submit('1234');
      await c.setLockAfter(after);
      return c;
    }

    void away(AppLockCubit c, Duration d) {
      c
        ..lifecycleChanged(AppLifecycleState.inactive)
        ..lifecycleChanged(AppLifecycleState.hidden)
        ..lifecycleChanged(AppLifecycleState.paused);
      rig.clock.advance(d);
      c
        ..lifecycleChanged(AppLifecycleState.hidden)
        ..lifecycleChanged(AppLifecycleState.inactive)
        ..lifecycleChanged(AppLifecycleState.resumed);
    }

    test('Immediately locks as the app leaves', () async {
      final c = await unlocked(LockAfter.immediately);
      c.lifecycleChanged(AppLifecycleState.inactive);
      expect(c.state.locked, isFalse, reason: 'a system sheet is not away');
      c.lifecycleChanged(AppLifecycleState.hidden);
      expect(c.state.locked, isTrue);
      await c.close();
    });

    test('1 minute: not after 59 s, yes after 60 s', () async {
      final c = await unlocked(LockAfter.oneMinute);
      away(c, const Duration(seconds: 59));
      expect(c.state.locked, isFalse);
      away(c, const Duration(seconds: 60));
      expect(c.state.locked, isTrue);
      await c.close();
    });

    test('1 hour counts from when the app left, not each step', () async {
      final c = await unlocked(LockAfter.oneHour);
      c.lifecycleChanged(AppLifecycleState.hidden);
      rig.clock.advance(const Duration(minutes: 40));
      c.lifecycleChanged(AppLifecycleState.paused);
      rig.clock.advance(const Duration(minutes: 20));
      c.lifecycleChanged(AppLifecycleState.resumed);
      expect(c.state.locked, isTrue);
      await c.close();
    });

    test('a clock set back while away locks', () async {
      final c = await unlocked(LockAfter.oneHour);
      away(c, const Duration(minutes: -10));
      expect(c.state.locked, isTrue);
      await c.close();
    });

    test('the lock being off never locks', () async {
      final c = rig.cubit();
      await c.load();
      away(c, const Duration(days: 1));
      expect(c.state.locked, isFalse);
      await c.close();
    });

    test('the OS prompt pausing the app is not leaving it', () async {
      final c = await rig.locked(biometrics: true);
      await c.submit('1234');
      await c.setLockAfter(LockAfter.immediately);
      // Biometrics being turned on again, on a phone that pauses meanwhile.
      rig.biometricsOnce(BiometricResult.success);
      final turning = c.setBiometrics(on: true);
      expect(c.state.authenticating, isTrue);
      c.lifecycleChanged(AppLifecycleState.paused);
      expect(c.state.locked, isFalse);
      await turning;
      await c.close();
    });
  });

  group('AppLockCubit: unlocking', () {
    test('the right PIN unlocks; a wrong one says so', () async {
      final c = await rig.locked();
      expect(await c.submit('9999'), isFalse);
      expect(c.state.locked, isTrue);
      expect(c.state.effect, LockEffect.wrong);
      expect(c.state.attempts.failures, 1);
      expect(await c.submit('1234'), isTrue);
      expect(c.state.locked, isFalse);
      expect(c.state.effect, LockEffect.unlocked);
      expect(c.state.attempts, const LockAttempts());
      expect(await rig.store.attempts(), const LockAttempts());
      await c.close();
    });

    blocTest<AppLockCubit, AppLockState>(
      'checking shows while the hash runs',
      build: () => rig.cubit(),
      setUp: () async {
        final setup = await rig.locked();
        await setup.close();
      },
      act: (c) async {
        await c.load();
        await c.submit('1234');
      },
      skip: 1,
      expect: () => [
        isA<AppLockState>().having((s) => s.checking, 'checking', isTrue),
        isA<AppLockState>()
            .having((s) => s.checking, 'checking', isFalse)
            .having((s) => s.locked, 'locked', isTrue),
        isA<AppLockState>().having((s) => s.locked, 'locked', isFalse),
      ],
    );

    test('five wrong PINs wait 30 s, then 60 s, across restarts', () async {
      var c = await rig.locked();
      for (var i = 0; i < 4; i++) {
        await c.submit('0000');
        expect(c.state.attempts.waiting(c.now()), isFalse);
      }
      await c.submit('0000');
      expect(c.state.attempts.remaining(c.now()), LockPolicy.firstWait);

      // Even the right PIN isn't checked while waiting.
      final hashes = rig.hasher.calls;
      expect(await c.submit('1234'), isFalse);
      expect(rig.hasher.calls, hashes);
      expect(c.state.locked, isTrue);

      // A restart doesn't reset it.
      await c.close();
      c = rig.cubit();
      await c.load();
      expect(c.state.attempts.failures, 5);
      expect(c.state.attempts.remaining(c.now()), LockPolicy.firstWait);

      rig.clock.advance(const Duration(seconds: 30));
      await c.submit('0000');
      expect(c.state.attempts.remaining(c.now()), const Duration(seconds: 60));
      rig.clock.advance(const Duration(seconds: 60));
      expect(await c.submit('1234'), isTrue);
      expect(c.state.attempts.failures, 0);
      await c.close();
    });

    test('a stray touch on the pattern is wrong but not counted', () async {
      final c = await rig.locked(method: LockMethod.pattern);
      expect(await c.submit('04'), isFalse);
      expect(c.state.effect, LockEffect.wrong);
      expect(c.state.attempts.failures, 0);
      expect(rig.hasher.calls, 1, reason: 'only the hash made at setup');
      expect(await c.submit('0124'), isFalse);
      expect(c.state.attempts.failures, 1);
      await c.close();
    });

    test('an attempt counts before it is checked (killing the app '
        "mid-check doesn't reset the count)", () async {
      final c = await rig.locked();
      final store = rig.store;
      final checking = c.submit('0000');
      // Saved before the hash ran.
      expect((await store.attempts()).failures, 1);
      await checking;
      await c.close();
    });

    test('biometrics: offered once when the lock screen shows', () async {
      final c = await rig.locked(biometrics: true);
      expect(c.state.canUseBiometrics, isTrue);
      c.biometricReason = 'Unlock Camstead';
      rig.biometricsOnce(BiometricResult.failed);
      await c.promptBiometrics();
      expect(rig.biometrics.reasons, ['Unlock Camstead']);
      expect(c.state.locked, isTrue);
      await c.promptBiometrics();
      expect(rig.biometrics.prompts, 1, reason: 'not again until next time');
      rig.biometricsOnce(BiometricResult.success);
      expect(await c.unlockWithBiometrics(), isTrue);
      expect(c.state.locked, isFalse);
      await c.close();
    });

    test('biometrics: offered again on return to a locked app', () async {
      final c = await rig.locked(biometrics: true);
      await c.promptBiometrics();
      expect(rig.biometrics.prompts, 1);
      c.lifecycleChanged(AppLifecycleState.hidden);
      await c.promptBiometrics();
      expect(rig.biometrics.prompts, 1, reason: 'not while away');
      rig.biometricsOnce(BiometricResult.success);
      c.lifecycleChanged(AppLifecycleState.resumed);
      await pumpEventQueue();
      expect(rig.biometrics.prompts, 2);
      expect(c.state.locked, isFalse);
      await c.close();
    });

    test('biometrics gone from the phone: the button goes', () async {
      final c = await rig.locked(biometrics: true);
      rig.biometricsOnce(BiometricResult.unavailable);
      expect(await c.unlockWithBiometrics(), isFalse);
      expect(c.state.biometrics, isNull);
      expect(c.state.canUseBiometrics, isFalse);
      expect(c.state.locked, isTrue);
      await c.close();
    });

    test('a biometric success clears wrong PIN attempts', () async {
      final c = await rig.locked(biometrics: true);
      await c.submit('0000');
      rig.biometricsOnce(BiometricResult.success);
      await c.unlockWithBiometrics();
      expect(c.state.attempts, const LockAttempts());
      expect(await rig.store.attempts(), const LockAttempts());
      await c.close();
    });

    test('Forgot it? forgets the hubs and the lock', () async {
      final c = await rig.locked();
      await c.forgot();
      expect(rig.forgotten, 1);
      expect(c.state.locked, isFalse);
      expect(c.state.enabled, isFalse);
      expect(await rig.store.credential(), isNull);
      expect((await rig.store.settings()).enabled, isFalse);
      await c.close();
    });
  });

  group('AppLockCubit: settings', () {
    test('turning on saves the PIN and hides the app switcher', () async {
      final c = rig.cubit();
      await c.load();
      expect(await c.enable(LockMethod.pin, '246810'), isTrue);
      expect(c.state.enabled, isTrue);
      expect(c.state.locked, isFalse);
      expect(c.state.length, 6);
      expect(c.state.settings.hideInSwitcher, isTrue);
      expect(rig.privacy.calls, [true]);
      expect(await c.enable(LockMethod.pin, '1111'), isFalse);
      await c.close();
    });

    test('turning off and changing need the current PIN first', () async {
      final c = await rig.locked();
      await c.submit('1234');
      expect(await c.disable(), isFalse);
      expect(await c.change(LockMethod.pattern, '01258'), isFalse);

      expect(await c.verify('1234'), isTrue);
      expect(await c.change(LockMethod.pattern, '01258'), isTrue);
      expect(c.state.method, LockMethod.pattern);
      expect(await c.disable(), isFalse, reason: 'one change per check');

      expect(await c.verify('1234'), isFalse, reason: 'the old PIN is gone');
      expect(await c.verify('01258'), isTrue);
      expect(await c.disable(), isTrue);
      expect(c.state.enabled, isFalse);
      expect(await rig.store.credential(), isNull);
      await c.close();
    });

    test('a check made before locking is not reused', () async {
      final c = await rig.locked();
      await c.submit('1234');
      await c.setLockAfter(LockAfter.immediately);
      expect(await c.verify('1234'), isTrue);
      c
        ..lifecycleChanged(AppLifecycleState.hidden)
        ..lifecycleChanged(AppLifecycleState.resumed);
      await c.submit('1234');
      expect(await c.disable(), isFalse);
      await c.close();
    });

    test('biometrics turn on only after they worked once', () async {
      final c = await rig.locked();
      await c.submit('1234');
      await c.refreshBiometrics();
      expect(c.state.biometrics, BiometricKind.faceId);
      rig.biometricsOnce(BiometricResult.failed);
      expect(await c.setBiometrics(on: true), isFalse);
      expect(c.state.settings.biometrics, isFalse);
      rig.biometricsOnce(BiometricResult.success);
      expect(await c.setBiometrics(on: true), isTrue);
      expect(c.state.settings.biometrics, isTrue);
      expect(await c.setBiometrics(on: false), isTrue);
      expect(rig.biometrics.prompts, 2);
      await c.close();
    });

    test('a phone without biometrics offers none', () async {
      rig.biometrics.kind = null;
      final c = await rig.locked();
      await c.refreshBiometrics();
      expect(c.state.biometrics, isNull);
      expect(await c.setBiometrics(on: true), isFalse);
      await c.close();
    });

    blocTest<AppLockCubit, AppLockState>(
      'privacy switches are saved and applied',
      build: () => rig.cubit(),
      act: (c) async {
        await c.load();
        await c.setHideInSwitcher(on: true);
        await c.setHidePictures(on: false);
        await c.setLockAfter(LockAfter.fiveMinutes);
        await c.setHideInSwitcher(on: false);
      },
      verify: (c) async {
        expect(rig.privacy.calls, [true, false]);
        expect(
          await rig.store.settings(),
          const LockSettings(
            lockAfter: LockAfter.fiveMinutes,
            hidePictures: false,
          ),
        );
      },
    );
  });

  group('LockSetupCubit', () {
    late List<(LockMethod, String)> saved;
    LockSetupCubit setup({bool accept = true}) {
      saved = [];
      return LockSetupCubit(
        method: LockMethod.pin,
        save: (m, s) async {
          saved.add((m, s));
          return accept;
        },
      );
    }

    blocTest<LockSetupCubit, LockSetupState>(
      'enter, confirm, saved',
      build: setup,
      act: (c) async {
        await c.enter('2468');
        await c.enter('2468');
      },
      expect: () => [
        const LockSetupState(
          method: LockMethod.pin,
          step: LockSetupStep.confirm,
          first: '2468',
        ),
        const LockSetupState(
          method: LockMethod.pin,
          step: LockSetupStep.confirm,
          first: '2468',
          saving: true,
        ),
        const LockSetupState(
          method: LockMethod.pin,
          step: LockSetupStep.confirm,
          effect: LockSetupEffect.saved,
          effectId: 1,
        ),
      ],
      verify: (_) => expect(saved, [(LockMethod.pin, '2468')]),
    );

    blocTest<LockSetupCubit, LockSetupState>(
      'a different second entry starts again',
      build: setup,
      act: (c) async {
        await c.enter('2468');
        await c.enter('2469');
      },
      skip: 1,
      expect: () => [
        const LockSetupState(
          method: LockMethod.pin,
          effect: LockSetupEffect.mismatch,
          effectId: 1,
        ),
      ],
      verify: (_) => expect(saved, isEmpty),
    );

    blocTest<LockSetupCubit, LockSetupState>(
      'a pattern needs four dots; switching method starts over',
      build: setup,
      act: (c) async {
        c.setMethod(LockMethod.pattern);
        await c.enter('012');
        await c.enter('0124');
        c
          ..restart()
          ..setMethod(LockMethod.pin);
      },
      expect: () => [
        const LockSetupState(method: LockMethod.pattern),
        const LockSetupState(
          method: LockMethod.pattern,
          effect: LockSetupEffect.invalid,
          effectId: 1,
        ),
        const LockSetupState(
          method: LockMethod.pattern,
          step: LockSetupStep.confirm,
          first: '0124',
          effectId: 1,
        ),
        const LockSetupState(method: LockMethod.pattern, effectId: 1),
        const LockSetupState(method: LockMethod.pin, effectId: 1),
      ],
    );

    blocTest<LockSetupCubit, LockSetupState>(
      'refused when the lock would not take it',
      build: () => setup(accept: false),
      act: (c) async {
        await c.enter('2468');
        await c.enter('2468');
      },
      verify: (c) => expect(c.state.effect, LockSetupEffect.refused),
    );
  });
}
