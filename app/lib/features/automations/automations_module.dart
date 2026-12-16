import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/automations/presentation/cubit/automation_edit_cubit.dart';
import 'package:camstead/features/automations/presentation/cubit/automations_cubit.dart';
import 'package:camstead/features/timelapse/presentation/cubit/timelapse_cubit.dart';
import 'package:get_it/get_it.dart';

/// Automations (ADR 0038) and time lapse (ADR 0039).
void registerAutomations(GetIt getIt) {
  getIt
    ..registerFactoryParam<AutomationsCubit, HubRepository, void>(
      (hub, _) => AutomationsCubit(hub, timeZone: getIt<LocalTimeZone>()),
    )
    ..registerFactoryParam<
      AutomationEditCubit,
      HubRepository,
      AutomationEditArgs
    >(
      (hub, args) => AutomationEditCubit(
        hub,
        args: args,
        timeZone: getIt<LocalTimeZone>(),
      ),
    )
    ..registerFactoryParam<TimelapseCubit, HubRepository, String>(
      (hub, cameraId) => TimelapseCubit(
        hub,
        cameraId: cameraId,
        timeZone: getIt<LocalTimeZone>(),
        refreshEvery: TimelapseCubit.whileRunning,
      ),
    );
}
