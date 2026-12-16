import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/onboarding/domain/setup_guide.dart';
import 'package:camstead/features/onboarding/presentation/cubit/alerts_setup_cubit.dart';
import 'package:camstead/features/onboarding/presentation/cubit/setup_guide_cubit.dart';
import 'package:camstead/features/onboarding/presentation/widgets/alerts_sheet.dart';
import 'package:get_it/get_it.dart';

/// Which steps this device's guide has (design §2's variants).
GuideSetup guideSetupFor(HubRepository hub) {
  if (!hub.role.manages) return GuideSetup.member;
  if (PlatformCaps.current.desktop) return GuideSetup.desktop;
  if (phoneOnlyActive()) return GuideSetup.phoneOnly;
  return GuideSetup.owner;
}

void registerOnboarding(GetIt getIt) {
  getIt
    ..registerFactoryParam<SetupGuideCubit, HubRepository, void>((hub, _) {
      final prefs = getIt<LocalPrefs>();
      final sessions = getIt<HubSessions>();
      return SetupGuideCubit(
        hub: hub,
        prefs: prefs,
        permission: alertPermission(),
        setup: guideSetupFor(hub),
        clock: getIt<AppClock>().clock,
        pairedAt: sessions.hubs
            .where((h) => h.id == hub.hubId)
            .firstOrNull
            ?.pairedAt,
        // Phone only: this phone made the home's hub, or another hub paired.
        hubKept: () =>
            (prefs.getBool(LocalPrefs.kPhoneHubHome) ?? false) ||
            sessions.hubs.length > 1,
      );
    })
    ..registerFactoryParam<AlertsSetupCubit, HubRepository, void>(
      (hub, _) => AlertsSetupCubit(
        hub: hub,
        permission: alertPermission(),
        tests: !PlatformCaps.current.desktop,
        checksCloud:
            !PlatformCaps.current.desktop &&
            !hub.isDemo &&
            !(getIt.isRegistered<PhoneHub>() &&
                isPhoneHub(getIt<PhoneHub>(), hub.hubId)),
      ),
    );
}
