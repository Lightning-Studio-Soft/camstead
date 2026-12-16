import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/sharing/presentation/cubit/group_edit_cubit.dart';
import 'package:camstead/features/sharing/presentation/cubit/groups_cubit.dart';
import 'package:camstead/features/sharing/presentation/cubit/invite_cubit.dart';
import 'package:camstead/features/sharing/presentation/cubit/pair_requests_cubit.dart';
import 'package:camstead/features/sharing/presentation/cubit/person_cubit.dart';
import 'package:get_it/get_it.dart';

void registerSharing(GetIt getIt) {
  getIt
    // param2: the camera whose page it opened from (its Share row).
    ..registerFactoryParam<InviteCubit, HubRepository, String?>(
      (hub, cameraId) => InviteCubit(
        hub,
        clock: getIt<AppClock>().clock,
        timeZone: getIt<LocalTimeZone>().name,
        cameraId: cameraId,
      ),
    )
    ..registerFactoryParam<PersonCubit, HubRepository, String>(
      (hub, id) => PersonCubit(
        hub,
        id,
        clock: getIt<AppClock>().clock,
        timeZone: getIt<LocalTimeZone>().name,
      ),
    )
    // Access requests (ADR 0107).
    ..registerFactoryParam<PairRequestsCubit, HubRepository, void>(
      (hub, _) => PairRequestsCubit(
        hub,
        clock: getIt<AppClock>().clock,
        timeZone: getIt<LocalTimeZone>().name,
      ),
    )
    ..registerFactoryParam<GroupsCubit, HubRepository, void>(
      (hub, _) => GroupsCubit(hub),
    )
    ..registerFactoryParam<GroupEditCubit, HubRepository, String?>(
      (hub, id) => GroupEditCubit(hub, groupId: id),
    );
}
