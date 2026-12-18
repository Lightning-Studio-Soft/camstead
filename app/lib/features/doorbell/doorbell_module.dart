import 'dart:async';

import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/push/push_service.dart';
import 'package:camstead/features/doorbell/data/ring_pages.dart';
import 'package:camstead/features/doorbell/data/ring_pictures.dart';
import 'package:camstead/features/doorbell/presentation/cubit/ring_cubit.dart';
import 'package:get_it/get_it.dart';

/// Doorbell rings (ADR 0023): the in-app ring sheet. The pushes and their
/// Answer live in `core/push`, the answer itself in live view.
void registerDoorbell(GetIt getIt) {
  getIt
    ..registerLazySingleton<RingPictures>(RingPictures.new)
    ..registerLazySingleton<RingPages>(RingPages.new)
    ..registerLazySingleton<RingCubit>(
      () => RingCubit(
        sessions: getIt<HubSessions>(),
        // A ring answered or dismissed here clears its system alert too.
        clearAlert: (hubId, eventId) async {
          if (getIt.isRegistered<PushService>()) {
            await getIt<PushService>().delivery.clear(hubId, eventId);
          }
        },
      )..start(),
      dispose: (c) => unawaited(c.close()),
    );
}
