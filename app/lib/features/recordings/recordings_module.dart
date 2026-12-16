import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/gallery/gallery_saver.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/recordings/presentation/cubit/recordings_cubit.dart';
import 'package:get_it/get_it.dart';

void registerRecordings(GetIt getIt) {
  getIt.registerFactoryParam<RecordingsCubit, HubRepository, String>(
    (hub, cameraId) => RecordingsCubit(
      hub,
      cameraId: cameraId,
      clock: getIt<AppClock>().clock,
      sharer: getIt<Sharer>(),
      gallery: getIt<GallerySaver>(),
    ),
  );
}
