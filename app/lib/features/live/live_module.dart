import 'dart:typed_data';

import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/platform/linux_sound.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/live/data/demo_live_engine.dart';
import 'package:camstead/features/live/data/live_grid_store.dart';
import 'package:camstead/features/live/data/webrtc_live_engine.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/cubit/live_grid_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:get_it/get_it.dart';

/// Builds the live engine for a hub: WebRTC for a real hub, bundled
/// pictures for the demo hub. Tests register their own first.
typedef LiveEngineFactory = LiveEngine Function(HubRepository hub);

/// What the live grid's cubit is built with (ADR 0047).
class LiveGridArgs {
  const LiveGridArgs({
    required this.hub,
    required this.maxTiles,
    this.pictures = const {},
  });
  final HubRepository hub;

  /// 4 on a phone, 9 on a tablet (`LiveGridLayout.maxTilesFor`).
  final int maxTiles;

  /// The cameras tab's latest pictures, shown until each tile plays.
  final Map<String, Uint8List> pictures;
}

void registerLive(GetIt getIt) {
  if (!getIt.isRegistered<LiveEngineFactory>()) {
    getIt.registerSingleton<LiveEngineFactory>(
      (hub) => hub.isDemo
          ? DemoLiveEngine(hub)
          : WebRtcLiveEngine(
              hub,
              // A Linux with no sound server plays video only.
              sound:
                  !getIt.isRegistered<ComputerSound>() ||
                  getIt<ComputerSound>().available,
            ),
    );
  }
  if (!getIt.isRegistered<LiveGridStore>()) {
    getIt.registerLazySingleton<LiveGridStore>(
      () => PrefsLiveGridStore(getIt<LocalPrefs>()),
    );
  }
  getIt
    ..registerFactoryParam<LiveCubit, LiveArgs, void>(
      (args, _) => LiveCubit(
        hub: args.hub,
        engine: getIt<LiveEngineFactory>()(args.hub),
        sharer: getIt(),
        gallery: getIt(),
        clock: getIt<AppClock>().clock,
        cameraId: args.cameraId,
        camera: args.camera,
        placeholder: args.placeholder,
      ),
    )
    ..registerFactoryParam<LiveGridCubit, LiveGridArgs, void>(
      (args, _) => LiveGridCubit(
        hub: args.hub,
        engine: getIt<LiveEngineFactory>()(args.hub),
        store: getIt(),
        maxTiles: args.maxTiles,
        pictures: args.pictures,
      ),
    );
}
