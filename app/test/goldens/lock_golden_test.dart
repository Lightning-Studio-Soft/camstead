import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/lock/data/biometrics.dart';
import 'package:camstead/features/lock/data/lock_store.dart';
import 'package:camstead/features/lock/domain/lock_secret.dart';
import 'package:camstead/features/lock/domain/lock_settings.dart';
import 'package:camstead/features/lock/presentation/cubit/app_lock_cubit.dart';
import 'package:camstead/features/lock/presentation/cubit/lock_setup_cubit.dart';
import 'package:camstead/features/lock/presentation/screens/app_lock_screen.dart';
import 'package:camstead/features/lock/presentation/screens/lock_screen.dart';
import 'package:camstead/features/lock/presentation/screens/lock_setup_screen.dart';
import 'package:camstead/features/lock/presentation/screens/lock_verify_screen.dart';
import 'package:flutter/widgets.dart' show Size;
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../features/lock/lock_fakes.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

late LocalPrefs _prefs;

/// An app lock showing [state], with no OS prompts.
class SeededLock extends AppLockCubit {
  SeededLock(AppLockState state)
    : super(
        store: LockStore(secrets: MemorySecretStore(), prefs: _prefs),
        secrets: LockSecrets(hasher: FakeHasher()),
        biometrics: FakeBiometrics(),
        privacy: FakePrivacy(),
        clock: testClock,
        forgetHubs: () async {},
      ) {
    emit(state);
  }

  @override
  Future<void> promptBiometrics() async {}

  @override
  Future<void> refreshBiometrics() async {}
}

AppLockState _locked(LockMethod method, BiometricKind kind) => AppLockState(
  loaded: true,
  settings: const LockSettings(
    enabled: true,
    biometrics: true,
    hideInSwitcher: true,
  ),
  method: method,
  length: method == LockMethod.pin ? 4 : 5,
  locked: true,
  biometrics: kind,
);

BlocProvider<AppLockCubit> _lock(AppLockState s) =>
    BlocProvider<AppLockCubit>(create: (_) => SeededLock(s));

BlocProvider<LockSetupCubit> _setup(LockMethod method) =>
    BlocProvider<LockSetupCubit>(
      create: (_) => LockSetupCubit(method: method, save: (_, _) async => true),
    );

void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    _prefs = await LocalPrefs.open();
  });

  screenGolden(
    'lock screen pin',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [_lock(_locked(LockMethod.pin, BiometricKind.faceId))],
      const LockScreen(),
    ),
  );

  screenGolden(
    'lock screen pattern',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        _lock(_locked(LockMethod.pattern, BiometricKind.fingerprint)),
      ],
      const LockScreen(),
    ),
  );

  screenGolden(
    'app lock settings',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        _lock(
          _locked(LockMethod.pin, BiometricKind.faceId).copyWith(locked: false),
        ),
      ],
      const AppLockScreen(),
    ),
  );

  screenGolden(
    'lock verify',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        _lock(
          _locked(LockMethod.pin, BiometricKind.faceId).copyWith(locked: false),
        ),
      ],
      const LockVerifyScreen(),
    ),
  );

  screenGolden(
    'lock screen landscape',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(844, 390),
      providers: [_lock(_locked(LockMethod.pin, BiometricKind.fingerprint))],
      const LockScreen(),
    ),
  );

  screenGolden(
    'lock setup pin',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [_setup(LockMethod.pin)],
      const LockSetupView(),
    ),
  );

  screenGolden(
    'lock setup pattern',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [_setup(LockMethod.pattern)],
      // A "Z", as if being drawn.
      const LockSetupView(initialPattern: [0, 1, 2, 4, 6, 7, 8]),
    ),
  );
}
