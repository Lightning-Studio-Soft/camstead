import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/desktop/keyring.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/alerts/presentation/cubit/alerts_cubit.dart';
import 'package:camstead/features/alerts/presentation/screens/alerts_screen.dart';
import 'package:camstead/features/pairing/presentation/cubit/pairing_cubit.dart';
import 'package:camstead/features/pairing/presentation/screens/pair_screen.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../features/pairing/pair_flow_fake.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _SeededPairing extends PairingCubit {
  _SeededPairing(PairingState s) : super(FakePairFlow()) {
    emit(s);
  }
}

class _SeededAlerts extends AlertsCubit {
  _SeededAlerts(super._hub, AlertsState s)
    : super(timeZone: const LocalTimeZone('Europe/Paris'), clock: testClock) {
    emit(s);
  }
}

/// Where a computer differs from a phone (ADR 0109): pairing by link (no
/// scanner on Windows and Linux) and Notifications without alert pictures
/// (a computer's alerts are words). The Mac's menu bar is the system's,
/// so it has a widget test instead (`app_menu_bar_test.dart`).
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    GetIt.I.registerSingleton(
      KeyringStatus(secrets: MemorySecretStore(), needed: true),
    );
  });

  Widget pairing(WideScenario w, PairingState s) => wide(
    spec: w.spec,
    scale: w.scale,
    size: w.size,
    providers: [BlocProvider<PairingCubit>(create: (_) => _SeededPairing(s))],
    const PairView(),
  );

  desktopGolden('pair', (w) => pairing(w, const PairingState()));
  desktopGolden(
    'pair failed',
    (w) => pairing(
      w,
      const PairingState(
        stage: PairStage.failed,
        hubName: 'Home',
        failure: AppFailure(FailureKind.pinMismatch),
      ),
    ),
  );

  // Linux with no Secret Service: the line under Retry sits centred.
  desktopGolden(
    'keyring needed',
    (w) => wide(
      spec: w.spec,
      scale: w.scale,
      size: w.size,
      KeyringScreen(onBack: () async {}),
    ),
  );

  final hub = FakeHubRepository(clock: testClock, bundle: DiskBundle());
  desktopGolden(
    'alerts',
    os: AppOs.macos,
    (w) => wide(
      spec: w.spec,
      scale: w.scale,
      size: w.size,
      tab: 2,
      providers: [
        BlocProvider<AlertsCubit>(
          create: (_) => _SeededAlerts(
            hub,
            AlertsState(
              now: testNow,
              loading: false,
              cameras: DemoHub.cameras(testNow),
              settings: NotificationSettings(
                cameras: {
                  for (final c in DemoHub.cameras(testNow))
                    c.id: AlertKinds.defaults(c.capabilities.detections),
                },
              ),
            ),
          ),
        ),
      ],
      const AlertsView(),
    ),
  );
}
