@Tags(['golden'])
library;

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:camstead/features/cameras/presentation/widgets/home_status.dart';
import 'package:camstead/features/onboarding/domain/setup_guide.dart';
import 'package:camstead/features/onboarding/presentation/cubit/alerts_setup_cubit.dart';
import 'package:camstead/features/onboarding/presentation/cubit/setup_guide_cubit.dart';
import 'package:camstead/features/onboarding/presentation/widgets/alerts_sheet.dart';
import 'package:camstead/features/onboarding/presentation/widgets/os_prompts.dart';
import 'package:camstead/features/onboarding/presentation/widgets/setup_guide_card.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _SeededAlerts extends AlertsSetupCubit {
  _SeededAlerts(
    HubRepository hub,
    AlertsStage stage, {
    bool noCloud = false,
    bool turnsAway = true,
  }) : super(hub: hub, permission: FakeAlertPermission()) {
    emit(
      AlertsSetupState(stage: stage, noCloud: noCloud, turnsAway: turnsAway),
    );
  }
}

class _SeededGuide extends SetupGuideCubit {
  _SeededGuide(HubRepository hub, LocalPrefs prefs, SetupGuideState s)
    : super(
        hub: hub,
        prefs: prefs,
        permission: FakeAlertPermission(),
        setup: s.setup,
        clock: testClock,
      ) {
    emit(s);
  }
}

/// A sheet's content as it sits in its sheet (the sheet's own padding).
Widget sheet(ThemeSpec spec, double scale, Widget child) => phone(
  spec: spec,
  scale: scale,
  size: const Size(390, 900),
  Scaffold(
    body: SingleChildScrollView(
      padding: const EdgeInsets.all(CsSpace.s20),
      child: child,
    ),
  ),
);

void main() {
  final hub = fakeHub();
  late LocalPrefs prefs;
  late List<Camera> cameras;
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    cameras = (await hub.cameras()).valueOrNull!;
  });

  // Turn on alerts: says why first, then the phone's own prompt.
  for (final stage in [
    AlertsStage.explain,
    AlertsStage.blocked,
    AlertsStage.on,
  ]) {
    screenGolden(
      'alerts sheet ${stage.name}',
      (spec, scale) => sheet(
        spec,
        scale,
        BlocProvider<AlertsSetupCubit>(
          create: (_) => _SeededAlerts(hub, stage),
          child: const AlertsSheet(),
        ),
      ),
    );
  }

  // A doorbell alerts at Home too: Turn on leaves the home as it is.
  screenGolden(
    'alerts sheet at home',
    (spec, scale) => sheet(
      spec,
      scale,
      BlocProvider<AlertsSetupCubit>(
        create: (_) =>
            _SeededAlerts(hub, AlertsStage.explain, turnsAway: false),
        child: const AlertsSheet(),
      ),
    ),
  );

  // Allowed, but the hub has no cloud: Away from home first.
  screenGolden(
    'alerts sheet no cloud',
    (spec, scale) => sheet(
      spec,
      scale,
      BlocProvider<AlertsSetupCubit>(
        create: (_) => _SeededAlerts(hub, AlertsStage.on, noCloud: true),
        child: const AlertsSheet(),
      ),
    ),
  );

  // The guide's variants: a member, Phone only and a computer.
  screenGolden(
    'setup guide variants',
    (spec, scale) => sheet(
      spec,
      scale,
      Column(
        children: [
          for (final (setup, facts) in [
            (GuideSetup.member, const GuideFacts(cameras: 2, controls: false)),
            (
              GuideSetup.phoneOnly,
              const GuideFacts(cameras: 2, access: AlertAccess.on),
            ),
            (GuideSetup.desktop, const GuideFacts(cameras: 1)),
          ])
            BlocProvider<SetupGuideCubit>(
              create: (_) => _SeededGuide(
                hub,
                prefs,
                SetupGuideState(setup: setup, loaded: true, facts: facts),
              ),
              child: SetupGuideCard(manages: setup != GuideSetup.member),
            ),
        ],
      ),
    ),
  );

  // Opened from Settings with every step done (2026-12-14): ticked,
  // each still opens its place, and Close.
  screenGolden(
    'setup guide finished',
    (spec, scale) => sheet(
      spec,
      scale,
      BlocProvider<SetupGuideCubit>(
        create: (_) => _SeededGuide(
          hub,
          prefs,
          const SetupGuideState(
            setup: GuideSetup.owner,
            loaded: true,
            reopened: true,
            facts: GuideFacts(
              cameras: 2,
              away: true,
              access: AlertAccess.on,
              awayReady: true,
            ),
          ),
        ),
        child: const SetupGuideCard(manages: true),
      ),
    ),
  );

  // The home's status line in each state: a camera offline, this phone's
  // notifications off, the home at Home, and watching.
  screenGolden(
    'home status lines',
    (spec, scale) => sheet(
      spec,
      scale,
      Builder(
        builder: (context) {
          final all = cameras;
          final online = [
            for (final c in all)
              if (c.status != CameraStatus.offline) c,
          ];
          HomeStatus status(
            List<Camera> cameras,
            HubMode mode,
            AlertAccess access,
          ) => HomeStatus(
            cameras: cameras,
            mode: mode,
            controls: true,
            access: access,
            awayReady: true,
          );
          return Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              for (final s in [
                status(all, HubMode.away, AlertAccess.on),
                status(online, HubMode.away, AlertAccess.off),
                status(online, HubMode.home, AlertAccess.on),
                status(online, HubMode.away, AlertAccess.on),
              ])
                HomeStatusLine(status: s, onOpen: () {}, onTurnOn: () {}),
            ],
          );
        },
      ),
    ),
  );

  // Before Windows' firewall and macOS' Local Network prompts, and after a
  // refusal of the latter.
  for (final prompt in OsPrompt.values) {
    screenGolden(
      'os prompt ${prompt.name}',
      (spec, scale) => sheet(spec, scale, OsPromptSheet(prompt: prompt)),
    );
  }
  screenGolden(
    'local network off',
    (spec, scale) => sheet(spec, scale, const LocalNetworkOffSheet()),
  );
}
