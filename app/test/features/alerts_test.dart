import 'dart:async';

import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/features/alerts/presentation/cubit/alerts_cubit.dart';
import 'package:camstead/features/alerts/presentation/screens/alerts_screen.dart';
import 'package:camstead/features/alerts/presentation/screens/camera_alerts_screen.dart';
import 'package:camstead/features/cameras/data/camera_cache.dart';
import 'package:camstead/features/cameras/presentation/cubit/cameras_cubit.dart';
import 'package:clock/clock.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';
import 'settings/settings_screens_test.dart' show frames;

/// The demo hub, keeping what the phone saves (or refusing it).
class NotifyHub extends FakeHubRepository {
  NotifyHub({super.role}) : super(clock: testClock, bundle: DiskBundle());

  final saved = <NotificationSettings>[];
  final snoozed = <(String, int)>[];
  AppFailure? refuse;

  /// When set, a save waits for it (a slow hub).
  Completer<void>? hold;

  @override
  Future<Result<NotificationSettings>> setNotificationSettings(
    NotificationSettings settings,
  ) async {
    saved.add(settings);
    final wait = hold;
    hold = null;
    await wait?.future;
    if (refuse case final f?) return Err(f);
    return await super.setNotificationSettings(settings);
  }

  @override
  Future<Result<NotificationSettings>> snoozeAlerts(
    String cameraId, {
    required int minutes,
  }) async {
    snoozed.add((cameraId, minutes));
    if (refuse case final f?) return Err(f);
    return await super.snoozeAlerts(cameraId, minutes: minutes);
  }
}

AlertsCubit cubitOf(NotifyHub hub, {Clock? clock}) => AlertsCubit(
  hub,
  timeZone: const LocalTimeZone('Europe/Paris'),
  clock: clock ?? testClock,
);

const String door = DemoHub.doorId;
const String yard = DemoHub.yardId;
const String living = DemoHub.livingId;

void main() {
  CameraAlerts of(AlertsCubit c, String id) => c.state.of(c.state.camera(id)!);

  group('the kinds', () {
    test('a doorbell alerts at Home for rings and people, not its cars', () {
      final d = AlertKinds.defaults(const [
        Detection.motion,
        Detection.person,
        Detection.vehicle,
        Detection.visitor,
      ]);
      expect(d.on(HubMode.home), [Detection.visitor, Detection.person]);
      expect(d.on(HubMode.away), [Detection.visitor, Detection.person]);
    });

    test('other cameras only in Away, motion only where nothing else says', () {
      final smart = AlertKinds.defaults(const [
        Detection.motion,
        Detection.person,
        Detection.vehicle,
        Detection.cry,
      ]);
      expect(smart.on(HubMode.home), [Detection.cry]);
      expect(smart.on(HubMode.away), [
        Detection.person,
        Detection.vehicle,
        Detection.cry,
      ]);
      final plain = AlertKinds.defaults(const [Detection.motion]);
      expect(plain.on(HubMode.home), isEmpty);
      expect(plain.on(HubMode.away), [Detection.motion]);
    });

    test('snoozed, only rings are ready', () {
      final until = testNow.add(const Duration(minutes: 5));
      final d = AlertKinds.defaults(const [Detection.person, Detection.visitor])
          .withSnooze(until);
      expect(d.ready(HubMode.home, testNow), isTrue);
      final noRings = d.withKind(Detection.visitor, HubMode.home, on: false);
      expect(noRings.ready(HubMode.home, testNow), isFalse);
      expect(noRings.ready(HubMode.home, until), isTrue, reason: 'it ended');
    });

    test('until morning is the next 8:00 more than an hour away', () {
      int at(int h, [int m = 0]) =>
          SnoozeFor.morning.minutes(DateTime(2026, 10, 5, h, m));
      expect(at(22), 10 * 60);
      expect(at(1), 7 * 60);
      expect(at(7, 30), 24 * 60 + 30);
      expect(at(8), 24 * 60);
    });

    test('a quiet night belongs to the day it starts', () {
      const hours = GuestHours(
        days: [Weekday.fri],
        start: '22:00',
        end: '07:00',
        timeZone: 'Europe/Paris',
      );
      // 2026-10-02 is a Friday.
      expect(
        hours.quietUntil(DateTime(2026, 10, 2, 23)),
        DateTime(2026, 10, 3, 7),
      );
      expect(
        hours.quietUntil(DateTime(2026, 10, 3, 6, 59)),
        DateTime(2026, 10, 3, 7),
      );
      expect(hours.quietUntil(DateTime(2026, 10, 3, 7)), isNull);
      expect(hours.quietUntil(DateTime(2026, 10, 3, 23)), isNull);
      expect(hours.quietUntil(DateTime(2026, 10, 2, 6)), isNull);
    });
  });

  group('a hub with each kind in each mode', () {
    test('a tick saves that camera alone', () async {
      final hub = NotifyHub();
      final c = cubitOf(hub);
      await c.load();
      await c.setKind(yard, Detection.person, HubMode.home, on: true);
      expect(hub.saved.single.cameras!.keys, [yard]);
      expect(of(c, yard).on(HubMode.home), [Detection.person]);
      expect(of(c, living).on(HubMode.home), isEmpty);
      await c.setKind(yard, Detection.person, HubMode.away, on: false);
      expect(of(c, yard).on(HubMode.home), [Detection.person]);
      expect(of(c, yard).alerts(Detection.person, HubMode.away), isFalse);
      await c.close();
    });

    test('ticks while a save is out go together in the next one', () async {
      final hub = NotifyHub();
      final c = cubitOf(hub);
      await c.load();
      final slow = hub.hold = Completer<void>();
      final first = c.setKind(yard, Detection.person, HubMode.home, on: true);
      final second = c.setKind(yard, Detection.pet, HubMode.home, on: true);
      final third = c.setKind(living, Detection.pet, HubMode.home, on: true);
      await pumpEventQueue();
      expect(hub.saved, hasLength(1));
      slow.complete();
      await Future.wait([first, second, third]);
      expect(hub.saved, hasLength(2));
      expect(hub.saved.last.cameras!.keys, unorderedEquals([yard, living]));
      expect(of(c, yard).on(HubMode.home), [Detection.person, Detection.pet]);
      expect(of(c, living).on(HubMode.home), [Detection.pet]);
      await c.close();
    });

    test('a refused save shows what the hub has, and why', () async {
      final hub = NotifyHub()..refuse = const AppFailure(FailureKind.offline);
      final c = cubitOf(hub);
      await c.load();
      final effects = <AlertsEffect?>[];
      final sub = c.stream.listen((s) => effects.add(s.effect));
      await c.setKind(yard, Detection.person, HubMode.home, on: true);
      await pumpEventQueue();
      expect(of(c, yard).on(HubMode.home), isEmpty, reason: 'as it was');
      expect(effects, contains(AlertsEffect.failed));
      expect(c.state.failure?.kind, FailureKind.offline);
      await sub.cancel();
      await c.close();
    });

    test('use on all copies the kinds both have, never a snooze', () async {
      final hub = NotifyHub();
      final c = cubitOf(hub);
      await c.load();
      await c.snooze(living, SnoozeFor.hour);
      await c.useOnAll(door);
      expect(c.state.effect, AlertsEffect.copied);
      expect(hub.saved.single.cameras!.keys, isNot(contains(door)));
      // People from the door; rings aren't a kind the others have.
      expect(of(c, yard).on(HubMode.home), [Detection.person]);
      expect(of(c, yard).kinds, isNot(contains(Detection.visitor)));
      // Cars and pets the door has no tick for stay.
      expect(of(c, yard).on(HubMode.away), [
        Detection.person,
        Detection.vehicle,
        Detection.pet,
      ]);
      expect(of(c, living).snoozedAt(testNow), isTrue);
      expect(of(c, yard).snoozedAt(testNow), isFalse);
      await c.close();
    });

    test('snooze holds for what was picked, and ends', () async {
      final hub = NotifyHub();
      final c = cubitOf(hub);
      await c.load();
      await c.snooze(yard, SnoozeFor.fourHours);
      expect(hub.snoozed, [(yard, 240)]);
      expect(of(c, yard).snoozedUntil, testNow.add(const Duration(hours: 4)));
      expect(hub.saved, isEmpty, reason: 'its own call');
      await c.snooze(yard, null);
      expect(hub.snoozed.last, (yard, 0));
      expect(of(c, yard).snoozedUntil, isNull);
      await c.close();
    });

    test('the mode follows the hub, a guest reads it from the hub', () async {
      final hub = NotifyHub();
      final c = cubitOf(hub);
      await c.load();
      final ready = {
        for (final m in HubMode.values)
          m: c.state.cameras
              .where((x) => c.state.of(x).ready(m, testNow))
              .length,
      };
      hub.push(ModeChanged(ModeState(mode: HubMode.home, since: testNow)));
      await pumpEventQueue();
      expect(c.state.ready, ready[HubMode.home]);
      expect(c.state.ready, 1, reason: 'the front door');
      hub.push(ModeChanged(ModeState(mode: HubMode.away, since: testNow)));
      await pumpEventQueue();
      expect(c.state.ready, ready[HubMode.away]);
      await c.close();

      final guest = cubitOf(NotifyHub(role: HubRole.viewer));
      await guest.load();
      expect(guest.state.mode, isNotNull);
      await guest.close();
    });
  });

  group('an older hub', () {
    NotifyHub old(NotificationSettings lists) =>
        NotifyHub()..legacyAlerts = lists;

    test('reads its lists: Home is all of Away, or rings only', () async {
      final c = cubitOf(
        old(
          const NotificationSettings(
            mutedKinds: [Detection.motion],
            homeCameras: [yard],
            mutedCameras: [living],
            cameraMutedKinds: {
              yard: [Detection.pet],
            },
          ),
        ),
      );
      await c.load();
      expect(c.state.settings.perMode, isFalse);
      const both = [Detection.person, Detection.vehicle];
      expect(of(c, yard).on(HubMode.away), both);
      expect(of(c, yard).on(HubMode.home), both);
      expect(of(c, living).on(HubMode.away), isEmpty);
      expect(of(c, door).on(HubMode.home), [Detection.visitor]);
      await c.close();
    });

    test(
      'a tick writes the lists, and a global mute is split by camera',
      () async {
        final hub = old(
          const NotificationSettings(mutedKinds: [Detection.motion]),
        );
        final c = cubitOf(hub);
        await c.load();
        await c.setKind(yard, Detection.motion, HubMode.away, on: true);
        final lists = hub.saved.last;
        expect(lists.cameras, isNull);
        expect(lists.mutedKinds, isEmpty);
        expect(lists.cameraMutedKinds.keys, unorderedEquals([living, door]));
        // Home follows Away.
        await c.setKind(yard, Detection.person, HubMode.home, on: true);
        expect(hub.saved.last.homeCameras, [yard]);
        expect(of(c, yard).on(HubMode.home), of(c, yard).on(HubMode.away));
        await c.setKind(yard, Detection.person, HubMode.home, on: false);
        expect(hub.saved.last.homeCameras, isEmpty);
        expect(of(c, yard).on(HubMode.home), isEmpty);
        // The last kind off is the camera off.
        for (final k in of(c, yard).on(HubMode.away)) {
          await c.setKind(yard, k, HubMode.away, on: false);
        }
        expect(hub.saved.last.mutedCameras, [yard]);
        // Its last picks stay under that, for the camera page's switch.
        expect(hub.saved.last.cameraMutedKinds[yard], [
          Detection.person,
          Detection.pet,
          Detection.vehicle,
        ]);
        await c.setKind(yard, Detection.person, HubMode.away, on: true);
        expect(hub.saved.last.mutedCameras, isEmpty);
        expect(of(c, yard).on(HubMode.away), [Detection.person]);
        await c.close();
      },
    );

    test('no snooze', () async {
      final hub = old(const NotificationSettings());
      final c = cubitOf(hub);
      await c.load();
      await c.snooze(yard, SnoozeFor.hour);
      expect(hub.snoozed, isEmpty);
      await c.close();
    });
  });

  group("the words under I'm home and I'm away", () {
    CamerasState state(
      NotificationSettings? alerts, {
      bool phoneOnly = false,
    }) => CamerasState(
      cameras: DemoHub.cameras(testNow),
      alerts: alerts,
      phoneOnly: phoneOnly,
    );
    final picked = NotificationSettings(
      cameras: {
        for (final c in DemoHub.cameras(testNow))
          c.id: AlertKinds.defaults(c.capabilities.detections),
      },
    );

    test('count what this phone picked for each mode', () {
      final s = state(picked);
      // The garage reports nothing: never "All cameras".
      expect(s.alertsIn(HubMode.home), (on: 1, of: 4, only: 'Front Door'));
      expect(s.alertsIn(HubMode.away), (on: 3, of: 4, only: null));
      expect(state(picked, phoneOnly: true).alertsIn(HubMode.home)?.on, 0);
    });

    test('rings alone count, and a snooze does not change them', () {
      final rings = picked.cameras![door]!
          .withKind(Detection.person, HubMode.home, on: false)
          .withSnooze(testNow.add(const Duration(hours: 1)));
      final s = state(
        picked.copyWith(cameras: {...picked.cameras!, door: rings}),
      );
      expect(s.alertsIn(HubMode.home)?.only, 'Front Door');
      final away = picked.cameras![yard]!.withSnooze(
        testNow.add(const Duration(hours: 1)),
      );
      final snoozed = state(
        picked.copyWith(cameras: {...picked.cameras!, yard: away}),
      );
      expect(snoozed.alertsIn(HubMode.away)?.on, 3);
      expect(snoozed.alerting(HubMode.away, testNow), 2);
    });

    test('unknown while loading and with an older hub', () {
      for (final s in [state(null), state(const NotificationSettings())]) {
        expect(s.alertsIn(HubMode.home), isNull);
        expect(s.alerting(HubMode.away, testNow), isNull);
      }
    });

    test('follow a tick saved anywhere in the app', () async {
      final hub = NotifyHub();
      final cameras = CamerasCubit(
        hub: hub,
        cache: MemoryCameraCache(),
        clock: testClock,
      );
      await cameras.start();
      await pumpEventQueue();
      expect(cameras.state.alertsIn(HubMode.home)?.on, 1);
      final c = cubitOf(hub);
      await c.load();
      await c.setKind(yard, Detection.person, HubMode.home, on: true);
      await pumpEventQueue();
      expect(cameras.state.alertsIn(HubMode.home)?.on, 2);
      await c.close();
      await cameras.close();
    });
  });

  test('quiet hours start every night, 22:00 to 07:00, here', () async {
    final hub = NotifyHub();
    final c = cubitOf(hub);
    await c.load();
    await c.setQuietHours(on: true);
    expect(
      c.state.settings.quietHours,
      const GuestHours.nights('Europe/Paris'),
    );
    expect(hub.saved.last.cameras, isEmpty, reason: 'no camera changed');
    await c.toggleDay(Weekday.sat);
    await c.setTimes(start: '23:30');
    expect(c.state.settings.quietHours!.days, isNot(contains(Weekday.sat)));
    expect(c.state.settings.quietHours!.start, '23:30');
    // The same start and end can't be saved, nor a week with no days.
    await c.setTimes(end: '23:30');
    expect(c.state.settings.quietHours!.end, '07:00');
    for (final d in Weekday.values) {
      if (d != Weekday.sat) await c.toggleDay(d);
    }
    expect(c.state.settings.quietHours!.days, [Weekday.sun]);
    await c.setPictures(on: false);
    expect(hub.saved.last.pictures, isFalse);
    await c.setQuietHours(on: false);
    expect(c.state.settings.quietHours, isNull);
    await c.close();
  });

  Future<void> open(
    WidgetTester tester,
    NotifyHub hub,
    Widget view, {
    AlertAccess access = AlertAccess.on,
  }) async {
    GetIt.I.registerSingleton<AlertPermission>(
      FakeAlertPermission(access: access),
    );
    addTearDown(GetIt.I.reset);
    tester.view
      ..physicalSize = const Size(1170, 4200)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      themedApp(
        BlocProvider(
          create: (_) {
            final c = cubitOf(hub);
            unawaited(c.load());
            return c;
          },
          child: view,
        ),
      ),
    );
    await frames(tester);
  }

  testWidgets('the page says what alerts now, and a camera opens its ticks', (
    tester,
  ) async {
    final hub = NotifyHub();
    await hub.setMode(HubMode.home);
    await open(tester, hub, const AlertsView(phoneOnly: false));
    expect(find.text('Only Front Door alerts you'), findsOneWidget);
    expect(find.text('Right now, in Home mode'), findsOneWidget);

    await tester.tap(find.byKey(const Key('alerts.camera.$yard')));
    await frames(tester);
    expect(find.text('Backyard alerts'), findsOneWidget);
    // Home is the first column.
    await tester.tap(find.byKey(const Key('tick.person.0')));
    await frames(tester);
    expect(hub.saved.last.cameras![yard]!.home[Detection.person], isTrue);
    await tester.tap(find.byKey(const Key('alerts.snooze.hour')));
    await frames(tester);
    expect(hub.snoozed, [(yard, 60)]);
    expect(find.byKey(const Key('alerts.snoozed')), findsOneWidget);
    await tester.tap(find.byKey(const Key('alerts.snooze.end')));
    await frames(tester);

    await tester.pageBack();
    await frames(tester);
    expect(find.text('2 of 4 cameras alert you'), findsOneWidget);
  });

  testWidgets('alerts off on this phone come first, instead of the answer', (
    tester,
  ) async {
    await open(
      tester,
      NotifyHub(),
      const AlertsView(phoneOnly: false),
      access: AlertAccess.off,
    );
    expect(find.byKey(const Key('alerts.now')), findsNothing);
    final phone = tester.getTopLeft(find.byKey(const Key('alerts.phone')));
    final first = tester.getTopLeft(
      find.byKey(const Key('alerts.camera.$living')),
    );
    expect(phone.dy, lessThan(first.dy));
  });

  testWidgets('use on all cameras asks first', (tester) async {
    final hub = NotifyHub();
    await open(
      tester,
      hub,
      const CameraAlertsView(cameraId: door, phoneOnly: false),
    );
    expect(find.text('Rings still come'), findsOneWidget);
    await tester.tap(find.byKey(const Key('alerts.useOnAll')));
    await frames(tester);
    expect(hub.saved, isEmpty);
    await tester.tap(find.byKey(const Key('alerts.useOnAll.confirm')));
    await frames(tester);
    expect(hub.saved, hasLength(1));
    await tester.pump(const Duration(seconds: 10));
  });

  testWidgets('Phone only has Away alone, and no snooze', (tester) async {
    final hub = NotifyHub();
    await open(
      tester,
      hub,
      const CameraAlertsView(cameraId: yard, phoneOnly: true),
    );
    expect(find.text('Home'), findsNothing);
    expect(find.byKey(const Key('tick.person.1')), findsNothing);
    expect(find.byKey(const Key('alerts.snooze')), findsNothing);
    await tester.tap(find.byKey(const Key('tick.person.0')));
    await frames(tester);
    expect(hub.saved.last.cameras![yard]!.away[Detection.person], isFalse);
  });

  testWidgets('an older hub has both columns, no snooze, and says why', (
    tester,
  ) async {
    final hub = NotifyHub()..legacyAlerts = const NotificationSettings();
    await open(
      tester,
      hub,
      const CameraAlertsView(cameraId: yard, phoneOnly: false),
    );
    expect(find.byKey(const Key('tick.person.1')), findsOneWidget);
    expect(find.byKey(const Key('alerts.snooze')), findsNothing);
    expect(
      find.text('Update your hub to pick each kind at Home'),
      findsOneWidget,
    );
  });

  testWidgets('quiet hours show their days and times', (tester) async {
    final hub = NotifyHub();
    await open(tester, hub, const AlertsView(phoneOnly: false));
    expect(find.byKey(const Key('alerts.day.mon')), findsNothing);
    await tester.tap(find.byKey(const Key('alerts.quiet')));
    await frames(tester);
    expect(find.byKey(const Key('alerts.day.mon')), findsOneWidget);
    String value(String key) =>
        tester.widget<CsRow>(find.byKey(Key(key))).value!;
    expect(value('alerts.from'), startsWith('10:00'));
    expect(value('alerts.to'), startsWith('7:00'));
    expect(hub.saved.last.quietHours?.timeZone, 'Europe/Paris');
  });
}
