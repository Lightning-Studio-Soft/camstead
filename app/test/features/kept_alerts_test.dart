import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/alerts/kept_alerts.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/alerts/presentation/cubit/alerts_cubit.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fakes.dart';
import 'alerts_test.dart' show NotifyHub, living, yard;

/// A camera's alerts off and on again from the camera page: the person's
/// own picks come back, not the hub's defaults (2026-12-15).
void main() {
  late LocalPrefs prefs;
  late NotifyHub hub;
  late FakeAlertPermission permission;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    hub = NotifyHub();
    permission = FakeAlertPermission(access: AlertAccess.on);
  });

  AlertsCubit cubit() => AlertsCubit(
    hub,
    timeZone: const LocalTimeZone('Europe/Paris'),
    clock: testClock,
    access: permission.status,
    kept: KeptAlerts(prefs),
  );

  CameraAlerts of(AlertsCubit c, String id) => c.state.of(c.state.camera(id)!);

  /// The person's own picks for the Living Room: not the defaults.
  Future<CameraAlerts> custom(AlertsCubit c) async {
    await c.load(pictures: false);
    await c.setKind(living, Detection.motion, HubMode.home, on: true);
    await c.setKind(living, Detection.person, HubMode.away, on: false);
    final mine = of(c, living);
    expect(mine, isNot(AlertKinds.defaults(mine.kinds)));
    return mine;
  }

  test('off, then on: the same kinds, Home and Away', () async {
    final c = cubit();
    final mine = await custom(c);
    await c.setCamera(living, on: false);
    expect(of(c, living).anyOn, isFalse);
    await c.setCamera(living, on: true);
    expect(of(c, living).home, mine.home);
    expect(of(c, living).away, mine.away);
    await c.close();
  });

  test('kept on this device: a new start still has them', () async {
    final first = cubit();
    final mine = await custom(first);
    await first.setCamera(living, on: false);
    await first.close();
    final next = cubit();
    await next.load(pictures: false);
    await next.setCamera(living, on: true);
    expect(of(next, living).home, mine.home);
    expect(of(next, living).away, mine.away);
    await next.close();
  });

  test('per camera and per hub: the others get the defaults', () async {
    final c = cubit();
    await custom(c);
    await c.setCamera(living, on: false);
    await c.setCamera(yard, on: false);
    await c.setCamera(yard, on: true);
    expect(of(c, yard), AlertKinds.defaults(of(c, yard).kinds));
    // Another hub has kept nothing for the Living Room.
    final kept = KeptAlerts(prefs);
    expect(kept.read(hub.hubId, living), isNotNull);
    expect(kept.read('another-hub', living), isNull);
    await c.close();
  });

  test('nothing kept, or none of its kinds left: the hub defaults', () async {
    final c = cubit();
    await c.load(pictures: false);
    await c.setCamera(living, on: false);
    await KeptAlerts(prefs).forget(hub.hubId, living);
    await c.setCamera(living, on: true);
    expect(of(c, living), AlertKinds.defaults(of(c, living).kinds));
    // Picks for kinds this camera has not got.
    await c.setCamera(living, on: false);
    await KeptAlerts(prefs).keep(
      hub.hubId,
      living,
      const CameraAlerts(home: {'tractor': true}, away: {'tractor': true}),
    );
    await c.setCamera(living, on: true);
    expect(of(c, living), AlertKinds.defaults(of(c, living).kinds));
    await c.close();
  });

  test('picks that were all off give the defaults, never nothing', () async {
    final c = cubit();
    await c.load(pictures: false);
    await c.setCamera(living, on: false);
    final kinds = of(c, living).kinds;
    await KeptAlerts(prefs).keep(
      hub.hubId,
      living,
      CameraAlerts(
        home: {for (final k in kinds) k: false},
        away: {for (final k in kinds) k: false},
      ),
    );
    await c.setCamera(living, on: true);
    expect(of(c, living).anyOn, isTrue);
    await c.close();
  });

  test('picks changed elsewhere meanwhile: the newer ones win', () async {
    final c = cubit();
    final older = await custom(c);
    await c.setCamera(living, on: false);
    // Meanwhile this camera is set again from somewhere else.
    final newer = CameraAlerts(
      home: {for (final k in older.kinds) k: k == Detection.pet},
      away: {for (final k in older.kinds) k: k == Detection.pet},
    );
    expect(newer, isNot(older));
    await hub.setNotificationSettings(
      NotificationSettings(cameras: {living: newer}),
    );
    await c.load(pictures: false);
    // It alerts, so there is nothing to bring back: the newer picks stay.
    await c.setCamera(living, on: true);
    expect(of(c, living).home, newer.home);
    expect(of(c, living).away, newer.away);
    // And the older picks are gone: off and on brings back the newer ones.
    await c.setCamera(living, on: false);
    await c.setCamera(living, on: true);
    expect(of(c, living).home, newer.home);
    expect(of(c, living).away, newer.away);
    await c.close();
  });

  test('a hub that only has lists keeps the picks itself', () {
    final cam = DemoHub.cameras(testNow).firstWhere((c) => c.id == living);
    const old = NotificationSettings(homeCameras: [yard]);
    final off = old.withCamera(cam, on: false);
    expect(off.alertsFor(cam).anyOn, isFalse);
    // Whatever was kept here: its lists say it in full.
    final picks = AlertKinds.defaults(cam.capabilities.detections);
    expect(off.withCamera(cam, on: true, kept: picks), old);
  });

  test('a hub whose lists have every kind off: no switch to offer', () {
    final cam = DemoHub.cameras(testNow).firstWhere((c) => c.id == living);
    final lists = NotificationSettings(
      cameraMutedKinds: {living: cam.capabilities.detections},
    );
    expect(lists.canSwitch(cam), isFalse);
    expect(lists.withCamera(cam, on: true), lists);
    expect(const NotificationSettings().canSwitch(cam), isTrue);
    expect(const NotificationSettings(cameras: {}).canSwitch(cam), isTrue);
  });

  test('whether this phone may alert is read with the settings', () async {
    permission.access = AlertAccess.off;
    final c = cubit();
    expect(c.state.access, isNull);
    await c.load(pictures: false);
    expect(c.state.access, AlertAccess.off);
    permission.access = AlertAccess.on;
    await c.load(pictures: false);
    expect(c.state.access, AlertAccess.on);
    await c.close();
  });
}
