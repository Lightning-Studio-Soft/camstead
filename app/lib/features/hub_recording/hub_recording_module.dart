import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/hub_recording_cubit.dart';
import 'package:camstead/features/hub_recording/presentation/cubit/timeline_cubit.dart';
import 'package:get_it/get_it.dart';

/// Recording to the hub and the History timeline (ADR 0036).
void registerHubRecording(GetIt getIt) {
  getIt
    ..registerFactoryParam<HubRecordingCubit, HubRepository, String>(
      (hub, cameraId) => HubRecordingCubit(
        hub,
        cameraId: cameraId,
        refreshEvery: HubRecordingCubit.whileRecording,
      ),
    )
    ..registerFactoryParam<TimelineCubit, HubRepository, String>(
      (hub, cameraId) => TimelineCubit(
        hub,
        cameraId: cameraId,
        clock: getIt<AppClock>().clock,
      ),
    );
}
