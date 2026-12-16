import 'package:camstead/core/alerts/kept_alerts.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/alerts/presentation/cubit/alerts_cubit.dart';
import 'package:camstead/features/onboarding/presentation/widgets/alerts_sheet.dart';
import 'package:get_it/get_it.dart';

void registerAlertsModule(GetIt getIt) {
  getIt.registerFactoryParam<AlertsCubit, HubRepository, void>(
    (hub, _) => AlertsCubit(
      hub,
      timeZone: getIt<LocalTimeZone>(),
      clock: getIt<AppClock>().clock,
      access: () => alertPermission().status(),
      kept: getIt.isRegistered<LocalPrefs>()
          ? KeptAlerts(getIt<LocalPrefs>())
          : null,
    ),
  );
}
