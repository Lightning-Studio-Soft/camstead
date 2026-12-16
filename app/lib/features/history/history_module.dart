import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/history/data/clip_thumbs.dart';
import 'package:camstead/features/history/presentation/cubit/clip_player_cubit.dart';
import 'package:camstead/features/history/presentation/cubit/history_cubit.dart';
import 'package:get_it/get_it.dart';

void registerHistory(GetIt getIt) {
  getIt
    ..registerLazySingleton<ClipThumbs>(ClipThumbs.new)
    ..registerFactoryParam<HistoryCubit, HubRepository, void>(
      (hub, _) => HistoryCubit(hub),
    )
    ..registerFactoryParam<ClipPlayerCubit, HubRepository, HubClip>(
      (hub, clip) => ClipPlayerCubit(
        hub: hub,
        sharer: getIt(),
        gallery: getIt(),
        clip: clip,
      ),
    );
}
