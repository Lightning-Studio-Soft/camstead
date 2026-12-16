import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:camstead/features/alerts/alerts_module.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_module.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../features/cloud_recording/bundle_and_link_test.dart'
    show covers, storage;
import '../helpers/fake_live.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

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

/// The camera page's quick settings (2026-12-15): Cloud recording
/// and Alerts tiles with their sheets, from one tile to six.
void main() {
  late DemoRecording demo;
  late FakeAlertPermission permission;
  late FakeHubRepository owner;
  late FakeHubRepository snoozed;
  late FakeHubRepository admin;
  late FakeHubRepository viewer;

  Future<void> seed(FakeHubRepository h) => h.setNotificationSettings(
    NotificationSettings(
      cameras: {
        for (final c in DemoHub.cameras(testNow))
          c.id: AlertKinds.defaults(c.capabilities.detections),
      },
    ),
  );

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
    GetIt.I.registerSingleton<LocalTimeZone>(
      const LocalTimeZone('Europe/Paris'),
    );
    GetIt.I.registerSingleton<AlertPermission>(
      permission = FakeAlertPermission(access: AlertAccess.on),
    );
    registerAlertsModule(GetIt.I);
    registerCloudRecording(GetIt.I);
    demo = GetIt.I<DemoRecording>();
    owner = fakeHub();
    snoozed = fakeHub();
    admin = fakeHub(role: HubRole.admin);
    viewer = fakeHub(role: HubRole.viewer);
    for (final h in [owner, snoozed, admin, viewer]) {
      await seed(h);
    }
    await snoozed.snoozeAlerts(DemoHub.livingId, minutes: 60);
  });
  tearDownAll(GetIt.I.reset);

  /// The account as the scenario wants it.
  void cloud({
    bool bundle = false,
    CoveredState covered = CoveredState.active,
    bool offline = false,
  }) {
    demo.cloud
      ..bundle = bundle ? storage : null
      ..covered = bundle ? [covers(DemoHub.yardId, state: covered)] : []
      ..offline = offline;
  }

  Widget page(
    FakeHubRepository hub,
    String id,
    ThemeSpecScale w, {
    Size size = const Size(390, 1250),
  }) => phone(
    spec: w.spec,
    scale: w.scale,
    size: size,
    providers: [BlocProvider<LiveCubit>(create: (_) => _SeededLive(hub, id))],
    CameraView(hub: hub),
  );

  Future<void> tapTile(WidgetTester tester, String key) async {
    await precacheThenPump(8)(tester);
    final tiles = find.byKey(Key('live.tile.$key'));
    for (var i = 0; i < tiles.evaluate().length; i++) {
      await tester.ensureVisible(tiles.at(i));
      await tester.pump(const Duration(milliseconds: 100));
      await tester.tap(tiles.at(i), warnIfMissed: false);
    }
    await precacheThenPump(10)(tester);
  }

  void shot(
    String name,
    FakeHubRepository Function() hub,
    String id, {
    void Function()? account,
    String? tap,
    AlertAccess access = AlertAccess.on,
    Size size = const Size(390, 1250),
  }) => screenGolden(name, (spec, scale) {
    cloud();
    permission.access = access;
    account?.call();
    return page(hub(), id, (spec: spec, scale: scale), size: size);
  }, pump: tap == null ? precacheThenPump(10) : (t) => tapTile(t, tap));

  // Six tiles at 1x, and one a row at large text; Off, no value, Left out.
  shot('camera quick six tiles', () => owner, DemoHub.livingId);
  shot('camera quick no plan', () => owner, DemoHub.yardId);
  shot(
    'camera quick not answering',
    () => owner,
    DemoHub.livingId,
    account: () => cloud(offline: true),
  );
  shot(
    'camera quick left out',
    () => owner,
    DemoHub.yardId,
    account: () => cloud(bundle: true, covered: CoveredState.off),
  );
  // Five for an admin, one for a viewer, and the alerts snoozed.
  shot('camera quick admin', () => admin, DemoHub.livingId);
  shot('camera quick viewer', () => viewer, DemoHub.livingId);
  shot('camera quick snoozed', () => snoozed, DemoHub.livingId);

  // The sheets.
  shot(
    'camera quick sheet cloud no plan',
    () => owner,
    DemoHub.yardId,
    tap: 'cloud',
  );
  shot(
    'camera quick sheet cloud bundle',
    () => owner,
    DemoHub.yardId,
    account: () => cloud(bundle: true),
    tap: 'cloud',
  );
  shot(
    'camera quick sheet cloud left out',
    () => owner,
    DemoHub.yardId,
    account: () => cloud(bundle: true, covered: CoveredState.off),
    tap: 'cloud',
  );
  shot(
    'camera quick sheet cloud own plan',
    () => owner,
    DemoHub.livingId,
    tap: 'cloud',
  );
  shot(
    'camera quick sheet cloud not answering',
    () => owner,
    DemoHub.livingId,
    account: () => cloud(offline: true),
    tap: 'cloud',
  );
  shot(
    'camera quick sheet alerts',
    () => owner,
    DemoHub.livingId,
    tap: 'alerts',
  );
  shot(
    'camera quick sheet alerts snoozed',
    () => snoozed,
    DemoHub.livingId,
    tap: 'alerts',
  );
  // This phone can't alert: the tile says Off, the sheet's first row fixes it.
  shot(
    'camera quick alerts phone off',
    () => owner,
    DemoHub.livingId,
    access: AlertAccess.off,
  );
  shot(
    'camera quick sheet alerts phone off',
    () => owner,
    DemoHub.livingId,
    tap: 'alerts',
    access: AlertAccess.off,
  );
  shot(
    'camera quick sheet hub recording',
    () => owner,
    DemoHub.livingId,
    tap: 'recording',
  );

  // Beside the video on a wide window, a tablet and a desktop.
  wideGolden(
    'camera quick',
    (w) => wide(
      CameraView(hub: owner),
      spec: w.spec,
      scale: w.scale,
      size: w.size,
      providers: [
        BlocProvider<LiveCubit>(
          create: (_) => _SeededLive(owner, DemoHub.livingId),
        ),
      ],
    ),
    pump: precacheThenPump(10),
  );
}

typedef ThemeSpecScale = ({ThemeSpec spec, double scale});
