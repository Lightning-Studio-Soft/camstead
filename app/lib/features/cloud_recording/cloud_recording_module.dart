import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/gallery/gallery_saver.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/account/data/cloud_account_repository.dart';
import 'package:camstead/features/account/data/cloud_api.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:camstead/features/cloud_recording/data/clip_key_store.dart';
import 'package:camstead/features/cloud_recording/data/cloud_recording_repository.dart';
import 'package:camstead/features/cloud_recording/data/fake_recording_cloud.dart';
import 'package:camstead/features/cloud_recording/data/key_file_picker.dart';
import 'package:camstead/features/cloud_recording/data/phone_hub_keys.dart';
import 'package:camstead/features/cloud_recording/data/plans_recording_purchases.dart';
import 'package:camstead/features/cloud_recording/domain/clip_key_dto.dart';
import 'package:camstead/features/cloud_recording/domain/recording_cloud.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';
import 'package:camstead/features/cloud_recording/domain/recording_price.dart';
import 'package:camstead/features/cloud_recording/domain/recording_purchases.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/camera_cloud_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/clip_keys_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_clips_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_recording_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/plan_builder_cubit.dart';
import 'package:camstead/features/homes/data/recovery_codes.dart';
import 'package:camstead/features/homes/domain/homes_repository.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plans_repository.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:clock/clock.dart';
import 'package:get_it/get_it.dart';

/// Demo mode's account: a cloud in memory with the demo hub's plans, and a
/// store that always says yes.
class DemoRecording {
  /// [doorEnded]: the Front Door's plan ended, and the one left pays for the
  /// Living Room only (the screens and tests that show that state).
  DemoRecording(Clock clock, {bool doorEnded = false})
    : cloud = FakeRecordingCloud(clock: clock) {
    final living = FakeRecordingCloud.config(
      DemoHub.livingPlan,
      DemoHub.cloudUsage(DemoHub.livingId),
    );
    final door = FakeRecordingCloud.config(
      DemoHub.doorPlan,
      DemoHub.cloudUsage(DemoHub.doorId),
    );
    cloud
      ..seed(DemoHub.hubId, DemoHub.livingId, 'Living Room', living)
      ..seed(
        DemoHub.hubId,
        DemoHub.doorId,
        'Front Door',
        door,
        endedAt: doorEnded ? DemoHub.doorEndedAt(clock.now()) : null,
      )
      // The plan that pays for what records, as the store would have it.
      ..subscribe(
        recordingProductId(
          tierFor(living.priceCents + (doorEnded ? 0 : door.priceCents))!,
        ),
      );
    purchases = FakeRecordingPurchases(onSwitched: cloud.subscribe);
  }

  final FakeRecordingCloud cloud;
  late final FakeRecordingPurchases purchases;
}

/// No cloud recording in this build (no `CLOUD_URL`).
class UnavailableRecordingCloud implements RecordingCloud {
  const UnavailableRecordingCloud();

  static const _err = Err<RecordingEntitlement>(
    AppFailure(FailureKind.server, code: RecordingErrors.unavailable),
  );

  @override
  Future<Result<RecordingEntitlement>> plans() async => _err;

  @override
  Future<Result<RecordingEntitlement>> put(
    String hubId,
    String cameraId,
    RecordingCameraRequest request,
  ) async => _err;

  @override
  Future<Result<RecordingEntitlement>> remove(
    String hubId,
    String cameraId,
  ) async => _err;

  @override
  Future<Result<RecordingEntitlement>> setCovered(
    String hubId,
    String cameraId, {
    required bool off,
  }) async => _err;

  static const _off = Err<Never>(
    AppFailure(FailureKind.server, code: RecordingErrors.unavailable),
  );

  @override
  Future<Result<ClipKey?>> clipKey() async => _off;

  @override
  Future<Result<ClipKey>> setClipKey(ClipKeyRequest request) async => _off;

  @override
  Future<Result<void>> deleteClipKey() async => _off;

  @override
  Future<Result<ClipKeys?>> clipKeys() async => _off;

  @override
  Future<Result<void>> putClipKeys(ClipKeysRequest request) async => _off;
}

/// Cloud recording (phase 4b, contracts/recording.md): the overview, the
/// plan builder and cloud clips. Tests may register their own
/// [RecordingCloud], [RecordingPurchases] or [DemoRecording] first.
void registerCloudRecording(GetIt getIt) {
  if (!getIt.isRegistered<RecordingCloud>()) {
    getIt.registerLazySingleton<RecordingCloud>(() {
      final account = getIt<AccountRepository>();
      if (getIt<Env>().accountsEnabled && account is CloudAccountRepository) {
        // The account's one token holder (a second would refresh on its
        // own and revoke the session).
        return CloudRecordingRepository(
          dio: getIt<CloudApi>().dio,
          account: account,
        );
      }
      return const UnavailableRecordingCloud();
    });
  }
  // Tiers are bought like every plan (phase 4a): the store, then the cloud.
  if (!getIt.isRegistered<RecordingPurchases>()) {
    getIt.registerLazySingleton<RecordingPurchases>(
      () => PlansRecordingPurchases(getIt<PlansCubit>()),
    );
  }
  if (!getIt.isRegistered<DemoRecording>()) {
    getIt.registerLazySingleton<DemoRecording>(
      () => DemoRecording(getIt<AppClock>().clock),
    );
  }
  // Encrypt with your key (ADR 0035): the keyring in the keychain, the
  // document picker for key files, and the keys the hub inside the app
  // gets whenever it starts.
  if (!getIt.isRegistered<ClipKeyStore>()) {
    getIt.registerLazySingleton<ClipKeyStore>(
      () => getIt<SecretStore>() is SecureSecretStore
          ? ClipKeyStore.keychain()
          : ClipKeyStore(getIt<SecretStore>()),
    );
  }
  if (!getIt.isRegistered<KeyFilePicker>()) {
    getIt.registerLazySingleton<KeyFilePicker>(
      () => const SystemKeyFilePicker(),
    );
  }
  Future<String?> accountId() async => getIt.isRegistered<AccountRepository>()
      ? (await getIt<AccountRepository>().load())?.id
      : null;
  if (!getIt.isRegistered<PhoneHubKeys>()) {
    getIt.registerLazySingleton<PhoneHubKeys>(
      () => PhoneHubKeys(
        sessions: getIt<HubSessions>(),
        phone: getIt<PhoneHub>(),
        store: getIt<ClipKeyStore>(),
        accountId: accountId,
      ),
      dispose: (k) => k.dispose(),
    );
  }
  RecordingCloud cloudFor(HubRepository hub) =>
      hub.isDemo ? getIt<DemoRecording>().cloud : getIt<RecordingCloud>();
  RecordingPurchases purchasesFor(HubRepository hub) => hub.isDemo
      ? getIt<DemoRecording>().purchases
      : getIt<RecordingPurchases>();
  // The bundle's name (ADR 0118). The demo has none.
  Future<CloudTier?> Function()? tierOf(HubRepository hub) =>
      hub.isDemo || !getIt.isRegistered<PlansRepository>()
      ? null
      : () async => (await getIt<PlansRepository>().entitlements())
            .valueOrNull
            ?.paidCloud
            ?.tier;
  getIt
    ..registerFactoryParam<CloudRecordingCubit, HubRepository, void>(
      (hub, _) => CloudRecordingCubit(
        hub: hub,
        cloud: cloudFor(hub),
        purchases: purchasesFor(hub),
        tier: tierOf(hub),
        phoneOnly: !hub.isDemo && phoneOnlyActive(),
        checksHub: !hub.isDemo,
      ),
    )
    ..registerFactoryParam<CameraCloudCubit, HubRepository, String>(
      (hub, cameraId) => CameraCloudCubit(
        hub: hub,
        cloud: cloudFor(hub),
        cameraId: cameraId,
        phoneOnly: !hub.isDemo && phoneOnlyActive(),
        checksHub: !hub.isDemo,
      ),
    )
    ..registerFactoryParam<PlanBuilderCubit, HubRepository, String>((
      hub,
      cameraId,
    ) {
      // Phone only (ADR 0034): the camera uploads itself, and the hub
      // inside the app is linked to the account on the first plan.
      final phoneOnly = !hub.isDemo && phoneOnlyActive();
      return PlanBuilderCubit(
        hub: hub,
        cloud: cloudFor(hub),
        purchases: purchasesFor(hub),
        cameraId: cameraId,
        tier: tierOf(hub),
        selfUpload: phoneOnly,
        linkHub: phoneOnly && getIt.isRegistered<HomesRepository>()
            ? () => linkThisPhone(hub, getIt<HomesRepository>())
            : null,
      );
    })
    ..registerFactoryParam<CloudClipsCubit, HubRepository, String>(
      (hub, cameraId) => CloudClipsCubit(
        hub,
        cameraId: cameraId,
        clock: getIt<AppClock>().clock,
        sharer: getIt<Sharer>(),
        gallery: getIt<GallerySaver>(),
        resendKeys: (keyId) => getIt<PhoneHubKeys>().send(needing: keyId),
      ),
    )
    ..registerFactoryParam<ClipKeysCubit, HubRepository, void>((hub, _) {
      // Keys are only used by the hub inside this app, and live in the
      // account.
      final onPhone =
          !hub.isDemo &&
          getIt<Env>().accountsEnabled &&
          isPhoneHub(getIt<PhoneHub>(), hub.hubId);
      return ClipKeysCubit(
        cloud: cloudFor(hub),
        store: getIt<ClipKeyStore>(),
        codes: getIt<RecoveryCodes>(),
        accountId: accountId,
        sharer: getIt<Sharer>(),
        available: onPhone,
        toHub: onPhone
            ? (ring) async {
                final r = await hub.setCloudRecordingKeys(ring.toHub());
                if (r.failureOrNull case final f?) {
                  Log.w('clip-keys', 'the hub did not take the keys: $f');
                }
              }
            : null,
      );
    });
}

/// Links the hub inside the app to the signed-in account (a ticket from the
/// cloud, handed to the hub): what a cloud plan needs in Phone only. `null`
/// when it worked.
Future<AppFailure?> linkThisPhone(
  HubRepository hub,
  HomesRepository homes,
) async {
  final ticket = await homes.linkTicket();
  return switch (ticket) {
    Ok(:final value) => (await hub.linkAccount(value.ticket)).failureOrNull,
    Err(:final failure) => failure,
  };
}
