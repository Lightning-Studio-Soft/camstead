import 'dart:async';

import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/nearby_hubs.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/account/data/cloud_api.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/homes/data/cloud_homes_repository.dart';
import 'package:camstead/features/homes/data/hub_account_sync.dart';
import 'package:camstead/features/homes/data/plans_plus_gate.dart';
import 'package:camstead/features/homes/data/recovery_codes.dart';
import 'package:camstead/features/homes/data/rejoin_repository.dart';
import 'package:camstead/features/homes/domain/homes_repository.dart';
import 'package:camstead/features/homes/domain/plus_gate.dart';
import 'package:camstead/features/homes/presentation/cubit/account_link_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/alert_history_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/ask_home_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/backup_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/claim_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/homes_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/hub_link_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/join_requests_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/settings_sync_cubit.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:get_it/get_it.dart';

/// The account's homes (contracts/homes.md): restore and rejoin, hub
/// links, camera claims and join requests, backups, alert history and
/// settings sync. Tests may register their own [HomesRepository],
/// [RecoveryCodes] and [PushCipher] first.
void registerHomes(GetIt getIt) {
  final clock = getIt<AppClock>().clock;
  Future<bool> signedIn() async =>
      (await getIt<AccountRepository>().load()) != null;
  if (!getIt.isRegistered<HomesRepository>()) {
    getIt.registerLazySingleton<HomesRepository>(
      () => CloudHomesRepository(getIt<CloudApi>().dio),
    );
  }
  if (!getIt.isRegistered<PushCipher>()) {
    getIt.registerLazySingleton<PushCipher>(
      () => PushCipher(getIt<SecretStore>(), clock: clock),
    );
  }
  // "Needs Plus" reads the account's plan (features/plans) and opens
  // Settings → Plus; the hub's and the cloud's answers still decide.
  if (!getIt.isRegistered<PlusGate>()) {
    getIt.registerLazySingleton<PlusGate>(
      () => plansPlusGate(
        () => getIt.isRegistered<PlansCubit>()
            ? getIt<PlansCubit>().state.entitlements
            : null,
      ),
    );
  }
  // Hubs on this device's own network (contracts/homes.md §2a).
  if (!getIt.isRegistered<NearbyHubFinder>()) {
    getIt.registerLazySingleton<NearbyHubFinder>(NearbyHubFinder.new);
  }
  if (!getIt.isRegistered<RecoveryCodes>()) {
    getIt.registerLazySingleton<RecoveryCodes>(
      () => getIt<SecretStore>() is SecureSecretStore
          ? RecoveryCodes.keychain()
          : RecoveryCodes(getIt<SecretStore>()),
    );
  }
  getIt
    ..registerLazySingleton<RejoinRepository>(
      () => RejoinRepository(
        identity: getIt<DeviceIdentity>(),
        sessions: getIt<HubSessions>(),
        homes: getIt<HomesRepository>(),
        clock: clock,
      ),
    )
    ..registerLazySingleton<HubAccountSync>(
      () => HubAccountSync(
        sessions: getIt<HubSessions>(),
        account: getIt<AccountCubit>(),
        homes: getIt<HomesRepository>(),
        clock: clock,
      ),
      dispose: (s) => unawaited(s.dispose()),
    )
    ..registerFactory<HomesCubit>(
      () => HomesCubit(
        homes: getIt<HomesRepository>(),
        rejoin: getIt<RejoinRepository>().rejoin,
        pairedIds: () => getIt<HubSessions>().hubs.map((h) => h.id),
      ),
    )
    ..registerFactoryParam<AccountLinkCubit, HubRepository, void>(
      (hub, _) => AccountLinkCubit(
        hub: hub,
        homes: getIt<HomesRepository>(),
        signedIn: signedIn,
      ),
    )
    // Whose the hub is, and linking it from where a plan needs it.
    ..registerFactoryParam<HubLinkCubit, HubRepository, void>(
      (hub, _) => HubLinkCubit(
        hub: hub,
        homes: getIt<HomesRepository>(),
        account: getIt<AccountRepository>().load,
        phoneOnly: phoneOnlyActive(),
      ),
    )
    ..registerFactory<ClaimCubit>(
      () => ClaimCubit(
        homes: getIt<HomesRepository>(),
        signedIn: signedIn,
        pushPublicKey: getIt<PushCipher>().publicKey,
        deviceName: getIt<DeviceIdentity>().name,
      ),
    )
    ..registerFactory<JoinRequestsCubit>(
      () => JoinRequestsCubit(
        homes: getIt<HomesRepository>(),
        approveOnHub: (hubId, id, approval) => getIt<HubSessions>().withHub(
          hubId,
          (hub) => hub.approveJoin(id, approval),
        ),
        roleOn: (hubId) => getIt<HubSessions>().hubs
            .where((h) => h.id == hubId)
            .firstOrNull
            ?.role,
        openInvite: getIt<PushCipher>().openInvite,
        pair: getIt<PairingRepository>().pair,
        accessOn: (hubId) => _accessOn(getIt, hubId),
        inviteOnHub: (hubId, request) => getIt<HubSessions>().withHub(
          hubId,
          (hub) => hub.createInvite(request),
        ),
        clock: clock,
      ),
    )
    ..registerFactory<AskHomeCubit>(
      () => AskHomeCubit(
        homes: getIt<HomesRepository>(),
        find: (except, {required wider}) =>
            getIt<NearbyHubFinder>().find(except: except, wider: wider),
        pairedIds: () => getIt<HubSessions>().hubs.map((h) => h.id),
        publicKey: getIt<PushCipher>().publicKey,
        deviceName: getIt<DeviceIdentity>().name,
        openInvite: getIt<PushCipher>().openInvite,
        pair: getIt<PairingRepository>().pair,
      ),
    )
    ..registerFactoryParam<BackupCubit, HubRepository, void>(
      (hub, _) => BackupCubit(
        hub: hub,
        homes: getIt<HomesRepository>(),
        codes: getIt<RecoveryCodes>(),
        accountId: () async => (await getIt<AccountRepository>().load())?.id,
        swap: (restored) =>
            restoredHub(getIt<HubSessions>(), restored, clock.now()),
      ),
    )
    ..registerFactoryParam<AlertHistoryCubit, HubRepository, void>(
      (hub, _) => AlertHistoryCubit(
        hub: hub,
        homes: getIt<HomesRepository>(),
        secrets: getIt<SecretStore>(),
      ),
    )
    ..registerLazySingleton<SettingsSyncCubit>(
      () => SettingsSyncCubit(
        homes: getIt<HomesRepository>(),
        appearance: ThemeAppearance(getIt<ThemeCubit>()),
        prefs: getIt(),
        accountId: () async => (await getIt<AccountRepository>().load())?.id,
      ),
      dispose: (c) => unawaited(c.close()),
    );
}

/// What the hub [hubId] can give someone who asks to join its home: null
/// when this phone isn't paired with it or it doesn't answer.
Future<HomeAccess?> _accessOn(GetIt getIt, String hubId) =>
    getIt<HubSessions>().withHub<HomeAccess?>(hubId, (hub) async {
      final (cameras, groups) = await (hub.cameras(), hub.groups()).wait;
      if (cameras.valueOrNull == null || groups.valueOrNull == null) {
        return null;
      }
      return (
        cameras: cameras.valueOrNull!,
        groups: groups.valueOrNull!,
        roles: hub.role.grantable,
        timeZone: await getIt<LocalTimeZone>().name(),
      );
    });

/// The fresh hub restarted as the restored one (contracts/homes.md §4):
/// this phone's pairing moves to the restored identity (id, certificate,
/// key and token), keeping the addresses it reached the hub at, and the
/// app waits up to [wait] for the hub to answer again.
Future<void> restoredHub(
  HubSessions sessions,
  RestoreResponse restored,
  DateTime now, {
  Duration wait = const Duration(seconds: 40),
  Duration every = const Duration(seconds: 2),
}) async {
  final old = sessions.activeHub;
  if (old == null) return;
  final hub = PairedHub(
    id: restored.hub.id,
    name: restored.hub.name,
    addresses: old.addresses,
    vpnAddresses: old.vpnAddresses,
    helperUrl: old.helperUrl,
    fingerprint: restored.certFingerprint,
    publicKey: restored.hub.publicKey,
    deviceId: restored.deviceId,
    role: restored.role,
    pairedAt: now,
    lastAddress: old.lastAddress,
  ).withReach(restored.hub);
  await sessions.replace(old.id, hub, restored.token);
  for (var waited = Duration.zero; waited < wait; waited += every) {
    final active = sessions.active;
    if (active == null || active.hubId != hub.id) return;
    if ((await active.hub()).isOk) return;
    await Future<void>.delayed(every);
  }
  Log.w('homes', 'the restored hub did not answer yet');
}
