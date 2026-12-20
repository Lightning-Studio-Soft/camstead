import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/router/route_args.dart';
import 'package:camstead/features/events/presentation/cubit/event_detail_cubit.dart';
import 'package:get_it/get_it.dart';

void registerEvents(GetIt getIt) {
  getIt.registerFactoryParam<EventDetailCubit, HubRepository, EventRouteArgs>(
    (hub, args) => EventDetailCubit(
      hub: hub,
      thumbs: getIt(),
      event: args.event,
      cameraName: args.cameraName,
      clock: getIt<AppClock>().clock,
    ),
  );
}
