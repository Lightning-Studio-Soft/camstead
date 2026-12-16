import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/remote/remote_pair.dart';
import 'package:camstead/core/remote/remote_session.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/data/pending_pair_watcher.dart';
import 'package:camstead/features/pairing/presentation/cubit/pairing_cubit.dart';
import 'package:camstead/features/pairing/presentation/widgets/scanner_view.dart';
import 'package:get_it/get_it.dart';

void registerPairing(GetIt getIt) {
  getIt
    ..registerLazySingleton<PairingRepository>(
      () => PairingRepository(
        identity: getIt(),
        sessions: getIt(),
        clock: getIt<AppClock>().clock,
        secrets: getIt<SecretStore>(),
        // An invite opened away from home pairs through its helper.
        pairRemotely: (link) async => await remotePair(
          hubId: link.hubId,
          hubPublicKey: link.hubPublicKey!,
          code: link.code,
          identity: getIt<DeviceIdentity>(),
          clock: getIt<AppClock>().clock,
          rendezvous: await discoverRendezvous(link.helperUrl!),
        ),
        // A hub's own code away from home asks to join (ADR 0107).
        askRemotely: (link) async => await remoteAsk(
          hubId: link.hubId,
          hubPublicKey: link.hubPublicKey!,
          code: link.code,
          identity: getIt<DeviceIdentity>(),
          clock: getIt<AppClock>().clock,
          rendezvous: await discoverRendezvous(link.helperUrl!),
        ),
        statusRemotely: (pending) async => await remotePairStatus(
          hubId: pending.hub.id,
          hubPublicKey: pending.pairLink.hubPublicKey!,
          requestId: pending.requestId,
          identity: getIt<DeviceIdentity>(),
          clock: getIt<AppClock>().clock,
          rendezvous: await discoverRendezvous(pending.pairLink.helperUrl!),
        ),
      ),
    )
    ..registerLazySingleton<PendingPairWatcher>(
      () => PendingPairWatcher(
        getIt<PairingRepository>(),
        clock: getIt<AppClock>().clock,
      ),
    )
    ..registerFactory<PairingCubit>(
      () => PairingCubit(
        getIt<PairingRepository>(),
        clock: getIt<AppClock>().clock,
        onWait: () => getIt<PendingPairWatcher>().pause(),
        onLeave: () => getIt<PendingPairWatcher>().watch(),
      ),
    );
  if (PlatformCaps.current.qrScanner && !getIt.isRegistered<ScannerBuilder>()) {
    getIt.registerSingleton<ScannerBuilder>(buildMobileScanner);
  }
}
