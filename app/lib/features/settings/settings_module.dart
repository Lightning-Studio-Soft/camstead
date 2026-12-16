import 'dart:async';

import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/hub/hub_keep_alive.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/presence/presence_reporter.dart';
import 'package:camstead/core/push/ring_sound.dart';
import 'package:camstead/features/admin/data/hub_zone_seeder.dart';
import 'package:camstead/features/admin/presentation/cubit/time_p2p_cubits.dart';
import 'package:camstead/features/settings/presentation/cubit/activity_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/away_access_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/camera_manage_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/clip_storage_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/cloud_alerts_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/home_away_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/hub_settings_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/pair_phone_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/ring_sound_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/use_as_hub_cubit.dart';
import 'package:get_it/get_it.dart';

void registerSettings(GetIt getIt) {
  getIt
    ..registerFactoryParam<HubSettingsCubit, HubRepository, void>(
      (hub, _) => HubSettingsCubit(
        hub,
        onRenamed: (id, name) {
          if (!hub.isDemo) unawaited(getIt<HubSessions>().renamed(id, name));
        },
      ),
    )
    ..registerFactoryParam<CameraManageCubit, HubRepository, void>(
      (hub, _) => CameraManageCubit(hub),
    )
    ..registerFactoryParam<ActivityCubit, HubRepository, void>(
      (hub, _) => ActivityCubit(hub),
    )
    ..registerFactoryParam<AwayAccessCubit, HubRepository, void>(
      (hub, _) => AwayAccessCubit(hub),
    )
    ..registerFactoryParam<CloudAlertsCubit, HubRepository, void>(
      (hub, _) => CloudAlertsCubit(hub),
    )
    // Phones with RingSounds (bootstrap): the ring's sound (ADR 0119).
    ..registerFactory<RingSoundCubit>(
      () => RingSoundCubit(getIt<RingSounds>(), const SystemSoundFilePicker()),
    )
    ..registerFactoryParam<UseAsHubCubit, HubRepository, void>(
      (hub, _) => UseAsHubCubit(
        phone: getIt<PhoneHub>(),
        keepAlive: getIt<HubKeepAlive>(),
        hub: hub,
      ),
    )
    // Pair a phone with this computer's hub (ADR 0109).
    ..registerFactoryParam<PairPhoneCubit, HubRepository, void>(
      (hub, _) => PairPhoneCubit(
        phone: getIt<PhoneHub>(),
        hub: hub,
        clock: getIt<AppClock>().clock,
      ),
    )
    ..registerFactoryParam<ClipStorageCubit, HubRepository, void>(
      (hub, _) => ClipStorageCubit(hub),
    )
    ..registerFactoryParam<HomeAwayCubit, HubRepository, void>(
      (hub, _) => HomeAwayCubit(
        hub,
        reporter: getIt<PresenceReporter>(),
        timeZone: getIt<LocalTimeZone>().name,
      ),
    )
    // Camera time from the hub (2026-10-17, ADR 0043).
    ..registerFactoryParam<HubTimeCubit, HubRepository, void>(
      (hub, _) => HubTimeCubit(hub, timeZone: getIt<LocalTimeZone>()),
    );
  if (!getIt.isRegistered<HubZoneSeeder>()) {
    getIt.registerLazySingleton<HubZoneSeeder>(
      () => HubZoneSeeder(
        sessions: getIt<HubSessions>(),
        phone: getIt<PhoneHub>(),
        zone: getIt<LocalTimeZone>(),
      ),
      dispose: (s) => s.dispose(),
    );
  }
}
