import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/events/presentation/cubit/event_detail_cubit.dart';
import 'package:get_it/get_it.dart';

void registerEvents(GetIt getIt) {
  getIt.registerFactoryParam<EventDetailCubit, HubRepository, HubEvent>(
    (hub, event) => EventDetailCubit(hub: hub, thumbs: getIt(), event: event),
  );
}
