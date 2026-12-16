import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/admin/data/hub_zone_seeder.dart';
import 'package:camstead/features/admin/presentation/cubit/admin_cubits.dart';
import 'package:camstead/features/admin/presentation/cubit/time_p2p_cubits.dart';
import 'package:camstead/features/admin/presentation/screens/hub_time_screen.dart';
import 'package:camstead/features/admin/presentation/screens/network_screen.dart';
import 'package:camstead/features/admin/presentation/screens/time_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

const _ny = LocalTimeZone('America/New_York');
const String living = DemoHub.livingId;
const String yard = DemoHub.yardId;

/// A hub whose zone a test chooses (null: it doesn't know it yet), and what
/// reached it.
class _ZoneHub extends FakeHubRepository {
  _ZoneHub({this.zone, super.role})
    : super(clock: testClock, bundle: DiskBundle());
  String? zone;
  bool olderHub = false;
  final sent = <HubTimePatch>[];

  @override
  Future<Result<HubTime>> hubTime() async => olderHub
      ? const Err(AppFailure(FailureKind.unsupported, code: 'unsupported'))
      : Ok(HubTime(timeZone: zone, syncCameras: true));

  @override
  Future<Result<HubTime>> setHubTime(HubTimePatch patch) async {
    sent.add(patch);
    zone = patch.timeZone ?? zone;
    return Ok(HubTime(timeZone: zone, syncCameras: true));
  }
}

/// A hub that refuses every hub time write (it may still have taken it).
class _RefusingHub extends FakeHubRepository {
  _RefusingHub() : super(clock: testClock, bundle: DiskBundle());
  int writes = 0;

  @override
  Future<Result<HubTime>> setHubTime(HubTimePatch patch) async {
    writes++;
    return const Err(AppFailure(FailureKind.offline));
  }
}

/// A hub whose network write fails.
class _NetworkFails extends FakeHubRepository {
  _NetworkFails() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<NetworkSettings>> setCameraNetwork(
    String cameraId,
    NetworkPatch patch,
  ) async => const Err(
    AppFailure(FailureKind.unknown, code: 'camera_offline', status: 409),
  );
}

PairedHub _paired(String id, {HubRole role = HubRole.owner}) => PairedHub(
  id: id,
  name: 'Home',
  addresses: const [],
  fingerprint: fakeB64,
  publicKey: fakeB64,
  deviceId: 'd1',
  role: role,
  pairedAt: testNow,
);

void main() {
  group('HubTimeCubit', () {
    blocTest<HubTimeCubit, HubTimeState>(
      "loads the hub's zone, the switch and each camera",
      build: () => HubTimeCubit(fakeHub(), timeZone: _ny),
      act: (c) => c.load(),
      verify: (c) {
        final t = c.state.time!;
        expect(t.timeZone, 'Europe/Lisbon');
        expect(t.syncCameras, isTrue);
        expect(t.camera(living)?.state, TimeSyncState.inStep);
        // The garage is a plain RTSP camera: nothing to set.
        expect(
          t.cameras.where((x) => x.state == TimeSyncState.unsupported),
          isNotEmpty,
        );
        expect(c.state.names[living], 'Living Room');
        expect(c.state.phoneZone, 'America/New_York');
        expect(c.canEdit, isTrue);
      },
    );

    blocTest<HubTimeCubit, HubTimeState>(
      "off, back on, and the phone's zone; nothing that changes nothing",
      build: () => HubTimeCubit(fakeHub(), timeZone: _ny),
      act: (c) async {
        await c.load();
        await c.setSync(on: false);
        expect(c.state.time!.cameras, isEmpty);
        expect(c.state.effect, HubTimeEffect.saved);
        await c.setSync(on: false);
        await c.setSync(on: true);
        await c.usePhoneZone();
        await c.usePhoneZone();
      },
      verify: (c) {
        expect(c.state.time!.timeZone, 'America/New_York');
        expect(c.state.time!.syncCameras, isTrue);
        expect((c.hub as FakeHubRepository).hubTimeWrites, const [
          HubTimePatch(syncCameras: false),
          HubTimePatch(syncCameras: true),
          HubTimePatch(timeZone: 'America/New_York'),
        ]);
      },
    );

    blocTest<HubTimeCubit, HubTimeState>(
      'admins read only',
      build: () => HubTimeCubit(fakeHub(role: HubRole.admin), timeZone: _ny),
      act: (c) async {
        await c.load();
        await c.setSync(on: false);
        await c.usePhoneZone();
      },
      verify: (c) {
        expect(c.canEdit, isFalse);
        expect(c.state.time!.syncCameras, isTrue);
        expect((c.hub as FakeHubRepository).hubTimeWrites, isEmpty);
      },
    );

    blocTest<HubTimeCubit, HubTimeState>(
      'a failed write reloads and is never sent again',
      build: () => HubTimeCubit(_RefusingHub(), timeZone: _ny),
      act: (c) async {
        await c.load();
        await c.setSync(on: false);
      },
      verify: (c) {
        expect((c.hub as _RefusingHub).writes, 1);
        expect(c.state.effect, HubTimeEffect.failed);
        expect(c.state.busy, isFalse);
        // What the hub says now.
        expect(c.state.time!.syncCameras, isTrue);
      },
    );

    blocTest<HubTimeCubit, HubTimeState>(
      'an older hub has none',
      build: () => HubTimeCubit(_ZoneHub()..olderHub = true, timeZone: _ny),
      act: (c) => c.load(),
      verify: (c) => expect(c.state.unsupported, isTrue),
    );
  });

  group('camera time that follows the hub', () {
    test('the zone and summer time stay; formats still change', () async {
      final hub = fakeHub();
      final t = (await hub.cameraTime(yard)).valueOrNull!;
      expect(t.follows?.timeZone, 'Europe/Lisbon');
      expect(t.follows?.state, TimeSyncState.inStep);
      // The demo hub has put it in step: Lisbon's offset, its clock right.
      expect(t.utcOffsetMinutes, 0);
      expect(t.clockOff, isFalse);
      final zone = await hub.setCameraTime(
        yard,
        CameraTimePatch(revision: t.revision, zone: 'America/New_York'),
      );
      expect(zone.failureOrNull?.code, 'follows_hub');
      final hours = await hub.setCameraTime(
        yard,
        CameraTimePatch(revision: t.revision, hourFormat: CameraHourFormat.h24),
      );
      expect(hours.valueOrNull?.hourFormat, CameraHourFormat.h24);
      expect(hours.valueOrNull?.follows, isNotNull);
      // A new zone for the hub: the camera follows it.
      await hub.setHubTime(const HubTimePatch(timeZone: 'Asia/Kolkata'));
      final india = (await hub.cameraTime(yard)).valueOrNull!;
      expect(india.utcOffsetMinutes, 330);
      expect(india.dst?.enabled, isFalse);
      // Off: as the camera has it, and the owner's to change.
      await hub.setHubTime(const HubTimePatch(syncCameras: false));
      final own = (await hub.cameraTime(yard)).valueOrNull!;
      expect(own.follows, isNull);
      final set = await hub.setCameraTime(
        yard,
        CameraTimePatch(revision: own.revision, utcOffsetMinutes: -300),
      );
      expect(set.valueOrNull?.utcOffsetMinutes, -300);
    });

    blocTest<CameraTimeCubit, AdminState<CameraTime>>(
      'the cubit sends no zone while it follows',
      build: () => CameraTimeCubit(fakeHub(), yard, timeZone: _ny),
      act: (c) async {
        await c.load();
        expect(c.state.value!.follows, isNotNull);
        await c.usePhoneZone();
      },
      verify: (c) {
        expect(c.state.effect, AdminEffect.failed);
        expect(c.state.failure?.code, 'follows_hub');
        expect(c.state.value!.utcOffsetMinutes, 0);
      },
    );
  });

  group('Reolink cloud connection', () {
    blocTest<NetworkCubit, AdminState<NetworkSettings>>(
      'off, then on again; nothing that changes nothing',
      build: () => NetworkCubit(fakeHub(), yard),
      act: (c) async {
        await c.load();
        expect(c.state.value!.p2p, isTrue);
        await c.setP2p(on: false);
        expect(c.state.value!.p2p, isFalse);
        await c.setP2p(on: false);
        await c.setP2p(on: true);
      },
      verify: (c) {
        expect(c.state.value!.p2p, isTrue);
        expect(c.state.effect, AdminEffect.saved);
        expect((c.hub as FakeHubRepository).adminWrites.map((w) => w.$2), [
          'network',
          'network',
        ]);
      },
    );

    blocTest<NetworkCubit, AdminState<NetworkSettings>>(
      'admins read it only',
      build: () => NetworkCubit(fakeHub(role: HubRole.admin), yard),
      act: (c) async {
        await c.load();
        await c.setP2p(on: false);
      },
      verify: (c) {
        expect(c.state.value!.p2p, isTrue);
        expect((c.hub as FakeHubRepository).adminWrites, isEmpty);
      },
    );

    test('the patch carries it only when set', () {
      expect(const NetworkPatch(revision: 'r', p2p: false).toJson(), {
        'revision': 'r',
        'p2p': false,
      });
      expect(const NetworkPatch(revision: 'r').toJson(), {'revision': 'r'});
    });
  });

  group('CloudOfferCubit (with Secure)', () {
    blocTest<CloudOfferCubit, CloudOfferState>(
      'offered while on, unticked; turned off after Secure when ticked',
      build: () => CloudOfferCubit(fakeHub(), living),
      act: (c) async {
        await c.load();
        expect(c.state.offered, isTrue);
        // Unticked until the owner ticks it (2026-10-18).
        expect(c.state.turnOff, isFalse);
        c.choose(turnOff: true);
        expect(await c.afterSecure(), isTrue);
        // Done: nothing more.
        expect(await c.afterSecure(), isFalse);
      },
      verify: (c) {
        expect(c.state.done, isTrue);
        expect(c.state.cloudOn, isFalse);
        expect((c.hub as FakeHubRepository).adminWrites.map((w) => w.$2), [
          'network',
        ]);
      },
    );

    blocTest<CloudOfferCubit, CloudOfferState>(
      'kept on by default, or when the owner unticks it',
      build: () => CloudOfferCubit(fakeHub(), living),
      act: (c) async {
        await c.load();
        expect(await c.afterSecure(), isFalse);
        c
          ..choose(turnOff: true)
          ..choose(turnOff: false);
        expect(await c.afterSecure(), isFalse);
      },
      verify: (c) {
        expect(c.state.done, isFalse);
        expect((c.hub as FakeHubRepository).adminWrites, isEmpty);
      },
    );

    blocTest<CloudOfferCubit, CloudOfferState>(
      'never offered to an admin',
      build: () => CloudOfferCubit(fakeHub(role: HubRole.admin), living),
      act: (c) => c.load(),
      verify: (c) => expect(c.state.offered, isFalse),
    );

    blocTest<CloudOfferCubit, CloudOfferState>(
      'a failed write says so and is not repeated',
      build: () => CloudOfferCubit(_NetworkFails(), living),
      act: (c) async {
        await c.load();
        c.choose(turnOff: true);
        expect(await c.afterSecure(), isFalse);
      },
      verify: (c) {
        expect(c.state.failure?.code, 'camera_offline');
        expect(c.state.done, isFalse);
        expect(c.state.busy, isFalse);
      },
    );
  });

  group('HubZoneSeeder', () {
    late AppDatabase db;
    late HubSessions sessions;
    late FakePhoneHub phone;
    late List<_ZoneHub> opened;
    late HubZoneSeeder seeder;
    String? zoneOfNext;
    var phoneZone = 'America/New_York';

    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      db = AppDatabase.memory();
      opened = [];
      zoneOfNext = null;
      phoneZone = 'America/New_York';
      sessions = HubSessions(
        store: HubStore(dao: db.hubsDao, secrets: MemorySecretStore()),
        prefs: await LocalPrefs.open(),
        open:
            (
              hub,
              token, {
              required onAddressChanged,
              required onUnauthorized,
              required onReachChanged,
            }) {
              final r = _ZoneHub(zone: zoneOfNext, role: hub.role);
              opened.add(r);
              return r;
            },
        openDemo: fakeHub,
      );
      phone = FakePhoneHub()..hubId = 'phone-hub';
      seeder = HubZoneSeeder(
        sessions: sessions,
        phone: phone,
        zone: _ZoneOf(() => phoneZone),
      )..start();
    });
    tearDown(() async {
      seeder.dispose();
      sessions.dispose();
      await db.close();
    });

    Future<void> settle() async {
      for (var i = 0; i < 5; i++) {
        await Future<void>.delayed(Duration.zero);
      }
    }

    test("a hub that doesn't know its zone gets the phone's", () async {
      await sessions.addPaired(_paired('home-hub'), 'token');
      await settle();
      expect(opened.single.sent, const [
        HubTimePatch(timeZone: 'America/New_York'),
      ]);
      // Known now: nothing again.
      expect(await seeder.seed(), isFalse);
      expect(opened.single.sent, hasLength(1));
    });

    test('a hub with its own zone keeps it', () async {
      zoneOfNext = 'Europe/Lisbon';
      await sessions.addPaired(_paired('home-hub'), 'token');
      await settle();
      expect(opened.single.sent, isEmpty);
    });

    test(
      'the hub inside the app follows the phone, each time it starts',
      () async {
        zoneOfNext = 'Europe/Lisbon';
        await sessions.addPaired(_paired('phone-hub'), 'token');
        await settle();
        final hub = opened.single;
        expect(hub.sent, const [HubTimePatch(timeZone: 'America/New_York')]);
        // The phone travelled; the hub restarted.
        phoneZone = 'Europe/Paris';
        await phone.start();
        await settle();
        expect(hub.sent.last, const HubTimePatch(timeZone: 'Europe/Paris'));
        // Same zone: nothing sent.
        await phone.start();
        await settle();
        expect(hub.sent, hasLength(2));
      },
    );

    test(
      "never as a member, in the demo, or with a zone it can't tell",
      () async {
        await sessions.addPaired(
          _paired('home-hub', role: HubRole.member),
          'token',
        );
        await settle();
        expect(opened.single.sent, isEmpty);
        await sessions.startDemo();
        await settle();
        // LocalTimeZone answers UTC when the platform can't say.
        phoneZone = 'UTC';
        await sessions.addPaired(_paired('other-hub'), 'token');
        await settle();
        expect(opened.last.sent, isEmpty);
      },
    );
  });

  group('screens', () {
    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      await registerScreenDeps();
    });
    tearDown(GetIt.I.reset);

    void tall(WidgetTester tester) {
      tester.view
        ..physicalSize = const Size(1170, 4200)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
    }

    Future<void> tapKey(WidgetTester tester, String key) async {
      await tester.ensureVisible(find.byKey(Key(key)));
      await tester.tap(find.byKey(Key(key)));
      await tester.pumpAndSettle();
    }

    testWidgets("Camera time: the switch, the phone's zone, the cameras", (
      tester,
    ) async {
      tall(tester);
      final hub = fakeHub();
      final cubit = HubTimeCubit(hub, timeZone: _ny);
      addTearDown(cubit.close);
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: cubit, child: const HubTimeView())),
      );
      await cubit.load();
      await tester.pumpAndSettle();
      expect(find.text('Europe/Lisbon'), findsOneWidget);
      expect(find.byKey(const Key('hubTime.camera.$living')), findsOneWidget);
      expect(find.text("Can't set here"), findsWidgets);

      await tapKey(tester, 'hubTime.zone');
      await tapKey(tester, 'hubTime.zone.phone');
      expect(find.text('America/New_York'), findsOneWidget);
      expect(find.text('Camera time saved'), findsOneWidget);

      await tapKey(tester, 'hubTime.sync');
      expect(find.byKey(const Key('hubTime.cameras')), findsNothing);
      expect(find.text('Cameras keep the time they have'), findsOneWidget);
      expect(hub.hubTimeWrites, const [
        HubTimePatch(timeZone: 'America/New_York'),
        HubTimePatch(syncCameras: false),
      ]);
    });

    testWidgets('Camera time: admins read, with the owner-only line', (
      tester,
    ) async {
      tall(tester);
      final cubit = HubTimeCubit(fakeHub(role: HubRole.admin), timeZone: _ny);
      addTearDown(cubit.close);
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: cubit, child: const HubTimeView())),
      );
      await cubit.load();
      await tester.pumpAndSettle();
      expect(find.text('Only the owner changes these'), findsOneWidget);
      final sync = tester.widget<CsSwitchRow>(
        find.byKey(const Key('hubTime.sync')),
      );
      expect(sync.onChanged, isNull);
    });

    testWidgets("Time: following the hub, the zone isn't changed here", (
      tester,
    ) async {
      tall(tester);
      final hub = fakeHub();
      final cubit = CameraTimeCubit(hub, yard, timeZone: _ny);
      addTearDown(cubit.close);
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: cubit, child: const TimeView())),
      );
      await cubit.load();
      await tester.pumpAndSettle();
      expect(find.text("Follows your hub's time zone"), findsOneWidget);
      expect(find.byKey(const Key('time.hubTime')), findsOneWidget);
      // The zone row opens nothing; summer time can't be switched.
      await tester.tap(find.byKey(const Key('time.zone')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('time.zone.offset.60')), findsNothing);
      final dst = tester.widget<CsSwitchRow>(find.byKey(const Key('time.dst')));
      expect(dst.onChanged, isNull);
      // The formats still change.
      await tapKey(tester, 'time.hours.24');
      expect(hub.adminWrites.map((w) => w.$2), ['time']);
    });

    testWidgets('Network: Reolink cloud off at once, on only when confirmed', (
      tester,
    ) async {
      tall(tester);
      final hub = fakeHub();
      final cubit = NetworkCubit(hub, yard);
      addTearDown(cubit.close);
      await tester.pumpWidget(
        themedApp(BlocProvider.value(value: cubit, child: const NetworkView())),
      );
      await cubit.load();
      await tester.pumpAndSettle();
      expect(find.text('Reolink cloud connection'), findsOneWidget);
      expect(find.text('Off is safer'), findsOneWidget);
      await tapKey(tester, 'network.p2p');
      expect(cubit.state.value!.p2p, isFalse);
      expect(find.text('Off is safer'), findsNothing);
      // On asks first; Cancel keeps it off.
      await tapKey(tester, 'network.p2p');
      expect(find.text('Turn on Reolink cloud?'), findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(cubit.state.value!.p2p, isFalse);
      await tapKey(tester, 'network.p2p');
      await tapKey(tester, 'network.p2p.confirm');
      expect(cubit.state.value!.p2p, isTrue);
      expect(hub.adminWrites.map((w) => w.$2), ['network', 'network']);
    });
  });
}

/// [LocalTimeZone] answering what a test says now.
class _ZoneOf extends LocalTimeZone {
  _ZoneOf(this._name);
  final String Function() _name;

  @override
  Future<String> name() async => _name();
}
