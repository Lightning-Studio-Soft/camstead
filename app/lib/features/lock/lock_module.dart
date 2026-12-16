import 'dart:async';

import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/lock/app_unlocked.dart';
import 'package:camstead/core/push/push_service.dart';
import 'package:camstead/features/account/data/cloud_api.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/lock/data/biometrics.dart';
import 'package:camstead/features/lock/data/lock_store.dart';
import 'package:camstead/features/lock/data/screen_privacy.dart';
import 'package:camstead/features/lock/domain/lock_secret.dart';
import 'package:camstead/features/lock/presentation/cubit/app_lock_cubit.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/data/pending_pair_watcher.dart';
import 'package:get_it/get_it.dart';

/// App lock (ADR 0009 decision 4). Tests may register their own
/// [Biometrics], [ScreenPrivacy] and [LockHasher] first.
void registerLock(GetIt getIt) {
  if (!getIt.isRegistered<Biometrics>()) {
    getIt.registerLazySingleton<Biometrics>(LocalAuthBiometrics.new);
  }
  if (!getIt.isRegistered<ScreenPrivacy>()) {
    getIt.registerSingleton<ScreenPrivacy>(const PlatformScreenPrivacy());
  }
  if (!getIt.isRegistered<LockHasher>()) {
    getIt.registerSingleton<LockHasher>(const Argon2idHasher());
  }
  getIt.registerLazySingleton<AppLockCubit>(
    () => AppLockCubit(
      store: LockStore(
        secrets: getIt(),
        prefs: getIt(),
        onPicturesChanged: () async {
          if (getIt.isRegistered<PushService>()) {
            await getIt<PushService>().updateShare();
          }
        },
      ),
      secrets: LockSecrets(hasher: getIt()),
      biometrics: getIt(),
      privacy: getIt(),
      clock: getIt<AppClock>().clock,
      // "Forgot it?": this phone forgets its hubs (ADR 0009), its own too.
      forgetHubs: () => forgetForLock(getIt),
      hasHubs: () =>
          getIt<HubSessions>().hasHub ||
          (getIt.isRegistered<PhoneHub>() && getIt<PhoneHub>().hubId != null),
    ),
    dispose: (c) => unawaited(c.close()),
  );
  getIt.registerLazySingleton<AppUnlocked>(
    () => _LockUnlocked(getIt<AppLockCubit>()),
  );
}

class _LockUnlocked implements AppUnlocked {
  _LockUnlocked(this._lock);
  final AppLockCubit _lock;

  @override
  Future<void> wait() async {
    if (!_lock.state.locked) return;
    await _lock.stream.firstWhere((s) => !s.locked);
  }
}

/// "Forgot it?" (ADR 0009): this phone forgets its hubs, and the hub inside
/// the app (Phone only, or Use as hub) goes with its cameras and their
/// passwords. Kept, setting Phone only up again would show every camera
/// without the lock.
Future<void> forgetForLock(GetIt getIt) async {
  if (getIt.isRegistered<PendingPairWatcher>()) {
    getIt<PendingPairWatcher>().stop();
  }
  if (getIt.isRegistered<PairFlow>()) {
    await getIt<PairFlow>().forget();
  }
  // Sign out of the Camstead account so a forgotten lock cannot rejoin a
  // linked home hub as Owner on home Wi-Fi without signing in again.
  if (getIt.isRegistered<AccountCubit>()) {
    await getIt<AccountCubit>().signOut();
  } else if (getIt.isRegistered<CloudApi>()) {
    await getIt<CloudApi>().tokens.clear();
  }
  await getIt<HubSessions>().forgetAll();
  if (getIt.isRegistered<PhoneHub>()) {
    final phone = getIt<PhoneHub>();
    if (phone.hubId != null) await phone.erase();
  }
  if (getIt.isRegistered<PushService>()) {
    await getIt<PushService>().updateShare();
  }
}
