import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:camstead/features/alerts/alerts_module.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_module.dart';
import 'package:camstead/features/cloud_recording/data/fake_recording_cloud.dart';
import 'package:camstead/features/cloud_recording/domain/recording_cloud.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/camera_settings_fixtures.dart';
import '../helpers/fake_live.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// The hub inside the app, as a real hub (the fake is the demo hub).
class _PhoneHubRepo extends FakeHubRepository {
  _PhoneHubRepo() : super(clock: testClock);
  @override
  bool get isDemo => false;
}

class _SeededLive extends LiveCubit {
  _SeededLive(HubRepository hub, String id)
    : super(
        hub: hub,
        engine: FakeLiveEngine(),
        sharer: RecordingSharer(),
        clock: testClock,
        cameraId: id,
      ) {
    emit(
      LiveState(
        cameraId: id,
        camera: DemoHub.cameras(testNow).firstWhere((c) => c.id == id),
      ),
    );
  }
}

/// The camera page's quick settings in Phone only, with an account
/// (2026-12-15): Cloud recording only for a camera that uploads itself (ADR
/// 0034), Alerts for any, and no hub's recording to change.
void main() {
  final hub = _PhoneHubRepo();

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    await registerPhoneOnly();
    await GetIt.I.unregister<Env>();
    GetIt.I.registerSingleton<Env>(
      const Env(
        name: 'test',
        devMenu: false,
        demoLiveEvents: false,
        cloudUrl: 'https://cloud.example',
      ),
    );
    GetIt.I.registerSingleton<LocalTimeZone>(
      const LocalTimeZone('Europe/Paris'),
    );
    GetIt.I.registerSingleton<AlertPermission>(
      FakeAlertPermission(access: AlertAccess.on),
    );
    registerAlertsModule(GetIt.I);
    registerCloudRecording(GetIt.I);
    await GetIt.I.unregister<RecordingCloud>();
    GetIt.I.registerSingleton<RecordingCloud>(
      FakeRecordingCloud(clock: testClock),
    );
  });
  tearDownAll(GetIt.I.reset);

  Widget page(String id, ThemeSpecScale w) => phone(
    spec: w.spec,
    scale: w.scale,
    size: const Size(390, 1100),
    providers: [BlocProvider<LiveCubit>(create: (_) => _SeededLive(hub, id))],
    CameraView(hub: hub),
  );

  // Uploads itself: Cloud recording shows, with no plan yet.
  screenGolden(
    'camera quick phone only uploads',
    (spec, scale) => page(DemoHub.livingId, (spec: spec, scale: scale)),
    pump: precacheThenPump(10),
  );
  // Doesn't: no Cloud recording tile, Alerts stays.
  screenGolden(
    'camera quick phone only no upload',
    (spec, scale) => page(DemoHub.yardId, (spec: spec, scale: scale)),
    pump: precacheThenPump(10),
  );
}

typedef ThemeSpecScale = ({ThemeSpec spec, double scale});
