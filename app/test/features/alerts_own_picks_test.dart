import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/core/alerts/camera_alerts.dart';
import 'package:camstead/core/alerts/kept_alerts.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/alerts/presentation/cubit/alerts_cubit.dart';
import 'package:camstead/features/live/presentation/widgets/camera_quick_sheets.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:clock/clock.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fakes.dart';
import 'alerts_test.dart' show NotifyHub, door, living, yard;

/// The camera page's switch never loses or widens a person's own alert
/// settings: on an older hub, with a slow hub, when a save fails, with two
/// pages open (the verifier's findings, 2026-12-15).
void main() {
  late LocalPrefs prefs;
  late _Hub hub;

  setUpAll(() => initializeDateFormatting('en'));
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    hub = _Hub();
  });

  AlertsCubit cubit({Clock? clock}) => AlertsCubit(
    hub,
    timeZone: const LocalTimeZone('Europe/Paris'),
    clock: clock ?? testClock,
    access: FakeAlertPermission(access: AlertAccess.on).status,
    kept: KeptAlerts(prefs),
  );

  CameraAlerts of(AlertsCubit c, String id) => c.state.of(c.state.camera(id)!);

  void same(CameraAlerts now, CameraAlerts before, {String? reason}) {
    expect(now.home, before.home, reason: '$reason, Home');
    expect(now.away, before.away, reason: '$reason, Away');
  }

  /// The person's own picks for the Living Room: not the defaults.
  Future<CameraAlerts> custom(AlertsCubit c) async {
    await c.load(pictures: false);
    await c.setKind(living, Detection.motion, HubMode.home, on: true);
    await c.setKind(living, Detection.person, HubMode.away, on: false);
    final mine = of(c, living);
    expect(mine, isNot(AlertKinds.defaults(mine.kinds)));
    return mine;
  }

  group('an older hub, which only has lists', () {
    const lists = <String, NotificationSettings>{
      'nothing chosen': NotificationSettings(),
      'alerts at Home too': NotificationSettings(homeCameras: [door, living]),
      'a kind off everywhere': NotificationSettings(
        mutedKinds: [Detection.motion],
      ),
      'its own kinds, at Home too': NotificationSettings(
        homeCameras: [living, yard],
        mutedKinds: [Detection.pet],
        cameraMutedKinds: {
          living: [Detection.person],
          door: [Detection.motion, Detection.visitor],
        },
      ),
    };

    for (final MapEntry(key: name, value: start) in lists.entries) {
      test('off then on leaves Home and Away as they were: $name', () async {
        hub.legacyAlerts = start;
        final c = cubit();
        await c.load(pictures: false);
        for (final id in [living, door, yard]) {
          final before = of(c, id);
          await c.setCamera(id, on: false);
          expect(of(c, id).anyOn, isFalse, reason: id);
          await c.setCamera(id, on: true);
          same(of(c, id), before, reason: '$name, $id');
          // The other lists never changed: no camera joined Home.
          expect(c.state.settings, start, reason: '$name, $id');
        }
        await c.close();
      });
    }

    test('its last tick off on the page, then on here: only that', () async {
      hub.legacyAlerts = const NotificationSettings(homeCameras: [living]);
      final c = cubit();
      await c.load(pictures: false);
      for (final k in [Detection.motion, Detection.pet]) {
        await c.setKind(living, k, HubMode.away, on: false);
      }
      final before = of(c, living);
      expect(before.on(HubMode.away), [Detection.person]);
      expect(before.on(HubMode.home), [Detection.person]);
      await c.setKind(living, Detection.person, HubMode.away, on: false);
      expect(of(c, living).anyOn, isFalse);
      await c.setCamera(living, on: true);
      same(of(c, living), before);
      // Off here, then one tick in Away on the page: not at Home too.
      await c.setCamera(living, on: false);
      await c.setKind(living, Detection.pet, HubMode.away, on: true);
      expect(of(c, living).on(HubMode.away), [Detection.pet]);
      expect(of(c, living).on(HubMode.home), isEmpty);
      await c.close();
    });
  });

  group('while the hub is slow', () {
    test('the settings read again during the save: the switch stays off and '
        'the picks are kept', () async {
      final c = cubit();
      final mine = await custom(c);
      final hold = hub.hold = Completer<void>();
      final off = c.setCamera(living, on: false);
      await pumpEventQueue();
      // What closing the sheet does: the hub still has the old settings.
      await c.load(pictures: false);
      expect(of(c, living).anyOn, isFalse);
      expect(KeptAlerts(prefs).read(hub.hubId, living), isNotNull);
      hold.complete();
      await off;
      expect(of(c, living).anyOn, isFalse);
      await c.setCamera(living, on: true);
      same(of(c, living), mine);
      await c.close();
    });

    test('a read asked before the choice and answered after the save is '
        'older', () async {
      final c = cubit();
      final mine = await custom(c);
      final late = hub.holdRead = Completer<void>();
      final reading = c.load(pictures: false);
      await pumpEventQueue();
      await c.setCamera(living, on: false);
      late.complete();
      await reading;
      expect(of(c, living).anyOn, isFalse);
      await c.setCamera(living, on: true);
      same(of(c, living), mine);
      await c.close();
    });

    test('a page opened meanwhile reads the old settings: the picks are '
        'still kept', () async {
      final c = cubit();
      final mine = await custom(c);
      final hold = hub.hold = Completer<void>();
      final off = c.setCamera(living, on: false);
      await pumpEventQueue();
      final page = cubit();
      await page.load();
      hold.complete();
      await off;
      await pumpEventQueue();
      // And it follows.
      expect(of(page, living).anyOn, isFalse);
      await page.close();
      await c.setCamera(living, on: true);
      same(of(c, living), mine);
      await c.close();
    });

    test('off, on and off again before it answers', () async {
      final c = cubit();
      final mine = await custom(c);
      final hold = hub.hold = Completer<void>();
      final taps = [
        c.setCamera(living, on: false),
        c.setCamera(living, on: true),
      ];
      await pumpEventQueue();
      hold.complete();
      await Future.wait(taps);
      same(of(c, living), mine, reason: 'off, on');
      final again = hub.hold = Completer<void>();
      final more = [
        c.setCamera(living, on: false),
        c.setCamera(living, on: true),
        c.setCamera(living, on: false),
      ];
      await pumpEventQueue();
      again.complete();
      await Future.wait(more);
      expect(of(c, living).anyOn, isFalse);
      await c.setCamera(living, on: true);
      same(of(c, living), mine, reason: 'off, on, off, on');
      await c.close();
    });

    test(
      'the page is left before the second tap went: it still goes',
      () async {
        final c = cubit();
        final mine = await custom(c);
        final hold = hub.hold = Completer<void>();
        final taps = [
          c.setCamera(living, on: false),
          c.setCamera(living, on: true),
        ];
        await pumpEventQueue();
        await c.close();
        hold.complete();
        await Future.wait(taps);
        final next = cubit();
        await next.load(pictures: false);
        same(of(next, living), mine);
        await next.close();
      },
    );
  });

  group('a save that fails', () {
    test('and the hub not answering at all: what it last said, not the '
        'choice', () async {
      final c = cubit();
      final mine = await custom(c);
      hub
        ..refuse = const AppFailure(FailureKind.offline)
        ..silent = true;
      await c.setCamera(living, on: false);
      same(of(c, living), mine);
      expect(c.state.effect, AlertsEffect.failed);
      await c.close();
    });

    test(
      'but the hub had it: the picks are still there to bring back',
      () async {
        final c = cubit();
        final mine = await custom(c);
        hub
          ..loseAnswer = true
          ..silent = true;
        await c.setCamera(living, on: false);
        same(of(c, living), mine, reason: 'as far as it knows');
        hub
          ..loseAnswer = false
          ..silent = false
          ..push(const Resynced());
        await pumpEventQueue();
        expect(of(c, living).anyOn, isFalse);
        await c.setCamera(living, on: true);
        same(of(c, living), mine);
        await c.close();
      },
    );

    test('a choice made while asking what it has is sent, not lost', () async {
      final c = cubit();
      await custom(c);
      hub.refuse = const AppFailure(FailureKind.server);
      final asking = hub.holdRead = Completer<void>();
      final off = c.setCamera(living, on: false);
      await pumpEventQueue();
      hub.refuse = null;
      final other = c.setKind(yard, Detection.person, HubMode.home, on: true);
      asking.complete();
      await Future.wait([off, other]);
      expect(of(c, yard).home[Detection.person], isTrue);
      final there = (await hub.notificationSettings()).valueOrNull!;
      expect(there.cameras![yard]!.home[Detection.person], isTrue);
      await c.close();
    });
  });

  group('another page', () {
    test('what it saves shows here at once', () async {
      final c = cubit();
      final page = cubit();
      await c.load(pictures: false);
      await page.load(pictures: false);
      await page.setKind(yard, Detection.person, HubMode.home, on: true);
      await pumpEventQueue();
      expect(of(c, yard).home[Detection.person], isTrue);
      await c.close();
      await page.close();
    });

    test('its quiet hours and snooze survive this switch', () async {
      final c = cubit();
      final page = cubit();
      await c.load(pictures: false);
      await page.load(pictures: false);
      await page.setQuietHours(on: true);
      await page.setPictures(on: false);
      await page.snooze(living, SnoozeFor.hour);
      await pumpEventQueue();
      await c.setCamera(living, on: false);
      await c.setCamera(living, on: true);
      final there = (await hub.notificationSettings()).valueOrNull!;
      expect(there.quietHours, isNotNull);
      expect(there.pictures, isFalse);
      expect(there.cameras![living]!.snoozedUntil, isNotNull);
      await c.close();
      await page.close();
    });

    test('every tick off there, on here: never more than there was', () async {
      final c = cubit();
      await c.load(pictures: false);
      for (final k in of(c, living).kinds) {
        for (final m in HubMode.values) {
          await c.setKind(living, k, m, on: k == Detection.pet);
        }
      }
      await c.setKind(living, Detection.pet, HubMode.home, on: false);
      final before = of(c, living);
      expect(before.on(HubMode.home), isEmpty);
      expect(before.on(HubMode.away), [Detection.pet]);
      await c.setKind(living, Detection.pet, HubMode.away, on: false);
      await c.setCamera(living, on: true);
      same(of(c, living), before);
      await c.close();
    });
  });

  test('a kind the camera got while it was off does not cost the picks from '
      'before', () async {
    final c = cubit();
    final mine = await custom(c);
    await c.setCamera(living, on: false);
    // The hub's AI looks at it now, and turns the new kind on by itself.
    hub.gained = true;
    await c.load(pictures: false);
    expect(of(c, living).on(HubMode.away), [Detection.vehicle]);
    await c.setCamera(living, on: false);
    await c.setCamera(living, on: true);
    for (final k in mine.kinds) {
      expect(of(c, living).home[k], mine.home[k], reason: k);
      expect(of(c, living).away[k], mine.away[k], reason: k);
    }
    await c.close();
  });

  test('a camera removed while its page is open: nothing to switch', () async {
    final c = cubit();
    await custom(c);
    await c.setCamera(living, on: false);
    final saves = hub.saved.length;
    await hub.removeCamera(living);
    await pumpEventQueue();
    expect(c.state.camera(living), isNull);
    expect(alertsValue(AppLocalizationsEn(), c.state, living, 'en'), isNull);
    await c.setCamera(living, on: true);
    expect(hub.saved, hasLength(saves));
    expect(KeptAlerts(prefs).read(hub.hubId, living), isNull);
    await c.close();
  });

  group('snoozed, then switched off', () {
    final l = AppLocalizationsEn();

    test('it says Off; on again, until when', () async {
      final c = cubit();
      await c.load(pictures: false);
      await c.snooze(living, SnoozeFor.hour);
      expect(alertsValue(l, c.state, living, 'en'), startsWith('Until '));
      await c.setCamera(living, on: false);
      expect(alertsValue(l, c.state, living, 'en'), 'Off');
      await c.setCamera(living, on: true);
      expect(alertsValue(l, c.state, living, 'en'), startsWith('Until '));
      await c.close();
    });

    test('the snooze ends while it is off: still Off, then On', () async {
      var now = testNow;
      final c = cubit(clock: Clock(() => now));
      final mine = await custom(c);
      await c.snooze(living, SnoozeFor.hour);
      await c.setCamera(living, on: false);
      expect(alertsValue(l, c.state, living, 'en'), 'Off');
      now = testNow.add(const Duration(hours: 2));
      await c.load(pictures: false);
      expect(alertsValue(l, c.state, living, 'en'), 'Off');
      await c.setCamera(living, on: true);
      expect(alertsValue(l, c.state, living, 'en'), 'On');
      same(of(c, living), mine);
      await c.close();
    });
  });

  test('a reconnect fetches pictures only for the page that shows '
      'them', () async {
    final c = cubit();
    final page = cubit();
    await c.load(pictures: false);
    for (final u in const [Resynced(), ReadsRefreshed()]) {
      hub.push(u);
      await pumpEventQueue();
    }
    expect(hub.snapshots, 0);
    expect(c.state.pictures, isEmpty);
    await c.close();
    await page.load();
    final asked = hub.snapshots;
    hub.push(const Resynced());
    await pumpEventQueue();
    expect(hub.snapshots, greaterThan(asked));
    await page.close();
  });
}

/// The demo hub, slow, silent or losing its answers.
class _Hub extends NotifyHub {
  /// The next read of the settings is answered with what the hub had when
  /// it was asked, once this completes.
  Completer<void>? holdRead;

  /// Reads of the settings never come.
  bool silent = false;

  /// Saves land and their answers don't.
  bool loseAnswer = false;

  /// The Living Room reports vehicles too, on in Away until chosen.
  bool gained = false;
  bool? _vehicles;
  int snapshots = 0;

  NotificationSettings _with(NotificationSettings s) {
    final own = s.cameras?[living];
    if (!gained || own == null) return s;
    return s.copyWith(
      cameras: {
        ...s.cameras!,
        living: CameraAlerts(
          home: {...own.home, Detection.vehicle: false},
          away: {...own.away, Detection.vehicle: _vehicles ?? true},
          snoozedUntil: own.snoozedUntil,
        ),
      },
    );
  }

  @override
  Future<Result<NotificationSettings>> notificationSettings() async {
    if (silent) return const Err(AppFailure(FailureKind.offline));
    final wait = holdRead;
    holdRead = null;
    final r = await super.notificationSettings();
    await wait?.future;
    return Ok(_with(r.valueOrNull!));
  }

  @override
  Future<Result<NotificationSettings>> setNotificationSettings(
    NotificationSettings settings,
  ) async {
    final vehicles = settings.cameras?[living]?.away[Detection.vehicle];
    final r = await super.setNotificationSettings(settings);
    if (loseAnswer) return const Err(AppFailure(FailureKind.offline));
    if (vehicles != null) _vehicles = vehicles;
    return switch (r) {
      Ok(:final value) => Ok(_with(value)),
      Err() => r,
    };
  }

  @override
  Future<Result<Uint8List>> snapshot(String cameraId, {String stream = 'sub'}) {
    snapshots++;
    return super.snapshot(cameraId, stream: stream);
  }
}
