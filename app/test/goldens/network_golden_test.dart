import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/network/phone_network.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:camstead/features/cameras/data/camera_cache.dart';
import 'package:camstead/features/cameras/presentation/cubit/cameras_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/cameras_screen.dart';
import 'package:camstead/features/settings/presentation/widgets/needs_hub_sheet.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fakes.dart';
import '../helpers/golden_support.dart';
import '../helpers/themed.dart';

/// Cameras tab with a fixed state (no network, no timers).
/// The hub inside the app, as a real hub (the fake is the demo hub).
class _PhoneHubRepo extends FakeHubRepository {
  _PhoneHubRepo() : super(clock: testClock);
  @override
  bool get isDemo => false;
}

class _SeededCameras extends CamerasCubit {
  _SeededCameras(CamerasState s)
    : super(
        hub: _PhoneHubRepo(),
        cache: MemoryCameraCache(),
        clock: testClock,
      ) {
    emit(s);
  }

  @override
  Future<void> refresh() async {}
}

/// Phone only and the phone's network (ADR 0048): away from home, the
/// cameras tab says why in one line, its tiles say "Out of reach", and the
/// info button's sheet has the ways to watch from anywhere; back on the
/// Wi-Fi, the tiles say "Connecting" at once.
void main() {
  late LocalPrefs prefs;
  final themes = <String, ThemeCubit>{};
  final cameras = DemoHub.cameras(testNow);

  setUpAll(() async {
    // App lock was offered already: no sheet over the cameras.
    SharedPreferences.setMockInitialValues({LocalPrefs.kLockOffered: true});
    prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    themes['grid'] = await themeCubit(prefs);
    themes['list'] = await themeCubit(
      prefs,
      const Appearance(grid: GridLayout.list),
    );
  });
  tearDownAll(GetIt.I.reset);

  CamerasState state(CameraStatus status, PhoneNetwork network) => CamerasState(
    status: CamerasStatus.ready,
    hub: DemoHub.hub(testNow, cameraCount: cameras.length),
    cameras: [for (final c in cameras) c.copyWith(status: status)],
    mode: ModeState(mode: HubMode.home, since: testNow, changedBy: 'You'),
    link: HubLink.online,
    network: network,
    phoneOnly: true,
  );

  Widget tab(String layout, CamerasState s, ThemeSpec spec, double scale) =>
      phone(
        spec: spec,
        scale: scale,
        providers: [
          BlocProvider<ThemeCubit>.value(value: themes[layout]!),
          BlocProvider<CamerasCubit>(create: (_) => _SeededCameras(s)),
        ],
        const CamerasView(),
      );

  for (final layout in ['grid', 'list']) {
    screenGolden(
      'cameras away $layout',
      (spec, scale) => tab(
        layout,
        state(CameraStatus.offline, PhoneNetwork.mobile),
        spec,
        scale,
      ),
      pump: precacheThenPump(8),
    );
  }

  screenGolden(
    'cameras back on wifi',
    (spec, scale) => tab(
      'grid',
      state(CameraStatus.connecting, PhoneNetwork.wifi),
      spec,
      scale,
    ),
    pump: precacheThenPump(8),
  );

  screenGolden(
    'needs a hub away',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Builder(
        builder: (context) => _sheet(
          context.l10n.settingsHubOnlyTitle,
          NeedsHubBody(
            feature: HubOnly.awayViewing,
            canBeHome: true,
            cardPath: SettingsPaths.cameras,
            onGo: (_) {},
          ),
        ),
      ),
    ),
  );
}

/// A sheet as it sits over a screen.
Widget _sheet(String title, Widget child) => Builder(
  builder: (context) {
    final t = context.cs;
    return Scaffold(
      body: Container(
        color: t.colors.scrim.withValues(alpha: 0.45),
        alignment: Alignment.bottomCenter,
        child: Material(
          color: t.colors.surfaceRaised,
          shape: RoundedRectangleBorder(borderRadius: t.radii.sheetTopBr),
          child: Padding(
            padding: const EdgeInsets.only(top: CsSpace.s24),
            child: CsSheet(title: title, scrollable: true, child: child),
          ),
        ),
      ),
    );
  },
);
