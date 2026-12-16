import 'dart:io';

import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/features/alerts/presentation/cubit/alerts_cubit.dart';
import 'package:camstead/features/alerts/presentation/screens/alerts_screen.dart';
import 'package:camstead/features/alerts/presentation/screens/camera_alerts_screen.dart';
import 'package:clock/clock.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _Seeded extends AlertsCubit {
  _Seeded(super._hub, AlertsState s)
    : super(
        timeZone: const LocalTimeZone('Europe/Paris'),
        clock: Clock.fixed(testNow),
      ) {
    emit(s);
  }
}

/// Settings → Alerts on the demo hub: at home only the front door alerts,
/// the garage is snoozed; a camera's ticks; quiet hours; an older hub and
/// Phone only.
void main() {
  final permission = FakeAlertPermission(access: AlertAccess.on);
  setUp(() => GetIt.I.registerSingleton<AlertPermission>(permission));
  tearDown(GetIt.I.reset);

  final hub = FakeHubRepository(clock: testClock, bundle: DiskBundle());
  final cameras = DemoHub.cameras(testNow);
  final pictures = {
    for (final c in cameras)
      c.id: File(DemoHub.sceneAsset(c.id)).readAsBytesSync(),
  };
  final settings = NotificationSettings(
    cameras: {
      for (final c in cameras)
        c.id: AlertKinds.defaults(c.capabilities.detections).withSnooze(
          c.id == DemoHub.yardId ? testNow.add(const Duration(hours: 2)) : null,
        ),
    },
  );
  final home = AlertsState(
    now: testNow,
    loading: false,
    cameras: cameras,
    settings: settings,
    mode: HubMode.home,
    pictures: pictures,
  );
  final away = home.copyWith(
    now: testNow,
    mode: HubMode.away,
    settings: settings.copyWith(
      quietHours: const GuestHours(
        days: [Weekday.mon, Weekday.tue, Weekday.wed, Weekday.thu, Weekday.fri],
        start: '22:00',
        end: '07:00',
        timeZone: 'Europe/Paris',
      ),
    ),
  );
  final old = AlertsState(
    now: testNow,
    loading: false,
    cameras: cameras,
    mode: HubMode.away,
    settings: const NotificationSettings(
      mutedKinds: [Detection.motion],
      homeCameras: [DemoHub.doorId],
    ),
  );

  List<BlocProvider> seeded(AlertsState s) => [
    BlocProvider<AlertsCubit>(create: (_) => _Seeded(hub, s)),
  ];

  void page(String name, Size size, AlertsState s, Widget view) => screenGolden(
    name,
    (spec, scale) =>
        phone(spec: spec, scale: scale, size: size, providers: seeded(s), view),
  );

  const front = CameraAlertsView(cameraId: DemoHub.doorId, phoneOnly: false);
  page(
    'alerts',
    const Size(390, 1240),
    home,
    const AlertsView(phoneOnly: false),
  );
  page(
    'alerts away',
    const Size(390, 1400),
    away,
    const AlertsView(phoneOnly: false),
  );
  page('alerts camera', const Size(390, 844), home, front);
  page(
    'alerts camera snoozed',
    const Size(390, 844),
    away,
    const CameraAlertsView(cameraId: DemoHub.yardId, phoneOnly: false),
  );
  page('alerts camera old hub', const Size(390, 844), old, front);
  page(
    'alerts camera phone only',
    const Size(390, 844),
    away,
    const CameraAlertsView(cameraId: DemoHub.yardId, phoneOnly: true),
  );

  wideGolden(
    'alerts',
    (w) => wide(
      spec: w.spec,
      scale: w.scale,
      size: w.size,
      providers: seeded(home),
      const AlertsView(phoneOnly: false),
    ),
  );
  wideGolden(
    'alerts camera',
    (w) => wide(
      spec: w.spec,
      scale: w.scale,
      size: w.size,
      providers: seeded(home),
      front,
    ),
  );
}
