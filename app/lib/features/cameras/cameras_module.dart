import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/network/network_watch.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/cameras/data/apple_matter.dart';
import 'package:camstead/features/cameras/data/camera_cache.dart';
import 'package:camstead/features/cameras/data/phone_wifi_reader.dart';
import 'package:camstead/features/cameras/domain/camera_wifi_setup.dart';
import 'package:camstead/features/cameras/domain/phone_wifi.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/cameras_cubit.dart';
import 'package:camstead/features/cameras/provisioning/reolink_ble.dart';
import 'package:camstead/features/cameras/provisioning/universal_ble_transport.dart';
import 'package:get_it/get_it.dart';

void registerCameras(GetIt getIt) {
  // Tests register their own first.
  if (!getIt.isRegistered<CameraWifiSetup>()) {
    getIt.registerSingleton<CameraWifiSetup>(NativeCameraWifiSetup());
  }
  // A new camera's network from the phone's own Wi-Fi (the name only).
  if (PlatformCaps.current.wifiName && !getIt.isRegistered<PhoneWifi>()) {
    getIt.registerSingleton<PhoneWifi>(PhoneWifiReader());
  }
  // New-camera Bluetooth setup, on a phone with the hub library (ADR 0031).
  if (PlatformCaps.current.bluetoothSetup &&
      !getIt.isRegistered<CameraBleSetup>()) {
    getIt.registerSingleton<CameraBleSetup>(
      ReolinkBleProvisioning(transport: const UniversalBleTransport()),
    );
  }
  // Matter through Apple's sheet on iOS (ADR 0102); Android keeps the
  // setup code field.
  if (PlatformCaps.current.appleMatter && !getIt.isRegistered<AppleMatter>()) {
    getIt.registerLazySingleton<AppleMatter>(
      () => PlatformAppleMatter(
        targetFor: (hub) => matterTargetFor(hub, getIt<HubStore>().token),
      ),
    );
  }
  getIt
    ..registerLazySingleton<CameraCache>(
      () => DriftCameraCache(
        dao: getIt<AppDatabase>().cameraCacheDao,
        clock: getIt<AppClock>().clock,
      ),
    )
    ..registerFactoryParam<CamerasCubit, HubRepository, void>(
      (hub, _) => CamerasCubit(
        hub: hub,
        cache: getIt(),
        clock: getIt<AppClock>().clock,
        // Phone only away from home says so (ADR 0048).
        network: getIt.isRegistered<NetworkWatch>()
            ? getIt<NetworkWatch>().network
            : null,
        phoneOnly: phoneOnlyActive,
      ),
    )
    ..registerFactoryParam<AddCameraCubit, HubRepository, void>(
      (hub, _) => AddCameraCubit(
        hub,
        apple: getIt.isRegistered<AppleMatter>() ? getIt<AppleMatter>() : null,
        // On iOS the hub inside the app has no Matter (ADR 0102).
        phoneHub: hub is RealHubRepository && hub.onDevice,
      ),
    );
}
