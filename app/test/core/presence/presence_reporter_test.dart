import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/presence/geofencer.dart';
import 'package:camstead/core/presence/home_fence.dart';
import 'package:camstead/core/presence/presence_reporter.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../hub/real_hub_repository_test.dart' show home;

/// The demo hub reached through the rendezvous.
class _RemoteHub extends FakeHubRepository {
  _RemoteHub() : super(clock: testClock, bundle: DiskBundle());

  @override
  bool get isRemote => true;
}

void main() {
  locationTests();
  late LocalPrefs prefs;
  late HubSessions sessions;
  late FakeHubRepository hub;

  Future<void> start(FakeHubRepository Function() open) async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    hub = open();
    sessions = HubSessions(
      store: HubStore(
        dao: GetIt.I<AppDatabase>().hubsDao,
        secrets: MemorySecretStore(),
      ),
      prefs: prefs,
      open: (
        h,
        t, {
        required onAddressChanged,
        required onUnauthorized,
        required onReachChanged,
      }) => hub,
      openDemo: () => hub,
    );
    await sessions.startDemo();
  }

  tearDown(() => GetIt.I.reset());

  Future<bool?> presence() async => (await hub.devices()).valueOrNull!
      .firstWhere((d) => d.current)
      .presence
      ?.home;

  test('reports nothing until this phone shares', () async {
    await start(fakeHub);
    final reporter = PresenceReporter(sessions: sessions, prefs: prefs)
      ..start();
    hub.connect();
    await pumpEventQueue();
    expect(await presence(), isNull);
    reporter.dispose();
  });

  test('home on the home network, every time the link comes back', () async {
    await start(fakeHub);
    final reporter = PresenceReporter(sessions: sessions, prefs: prefs)
      ..start();
    expect((await reporter.setSharing(hub, value: true)).isOk, isTrue);
    expect(reporter.sharing(hub.hubId), isTrue);
    expect(await presence(), isTrue);

    await hub.setPresence(home: false);
    hub.push(const LinkChanged(HubLink.online));
    await pumpEventQueue();
    expect(await presence(), isTrue, reason: 'reported again when online');

    expect((await reporter.setSharing(hub, value: false)).isOk, isTrue);
    expect(reporter.sharing(hub.hubId), isFalse);
    expect(await presence(), isNull);
    reporter.dispose();
  });

  test('away when the hub is reached through the rendezvous', () async {
    await start(_RemoteHub.new);
    final reporter = PresenceReporter(sessions: sessions, prefs: prefs)
      ..start();
    await reporter.setSharing(hub, value: true);
    expect(await presence(), isFalse);
    reporter.dispose();
  });
}

/// A paired (not demo) hub on the LAN or through the rendezvous, with the
/// demo hub's data.
class _PairedHub extends FakeHubRepository {
  _PairedHub({this.remote = false})
    : super(clock: testClock, bundle: DiskBundle());
  final bool remote;

  @override
  bool get isDemo => false;

  @override
  bool get isRemote => remote;

  @override
  String get hubId => home.id;
}

class _FakeGeofencer implements Geofencer {
  LocationAccess access = LocationAccess.always;
  ({double latitude, double longitude})? position = (
    latitude: 38.72,
    longitude: -9.14,
  );
  final watching = <String, (double, double, double)>{};
  Exception? watchError;

  @override
  Future<LocationAccess> requestAccess() async => access;

  @override
  Future<({double latitude, double longitude})?> here() async => position;

  @override
  Future<void> watch(
    String id, {
    required double latitude,
    required double longitude,
    required double radiusMeters,
  }) async {
    if (watchError case final e?) throw e;
    watching[id] = (latitude, longitude, radiusMeters);
  }

  @override
  Future<void> unwatch(String id) async => watching.remove(id);
}

void locationTests() {
  group('location', () {
    late LocalPrefs prefs;
    late HubSessions sessions;
    late _FakeGeofencer geo;
    late _PairedHub hub;

    Future<PresenceReporter> paired({bool remote = false}) async {
      SharedPreferences.setMockInitialValues({});
      prefs = await LocalPrefs.open();
      await registerScreenDeps(prefs: prefs);
      hub = _PairedHub(remote: remote);
      sessions = HubSessions(
        store: HubStore(
          dao: GetIt.I<AppDatabase>().hubsDao,
          secrets: MemorySecretStore(),
        ),
        prefs: prefs,
        open: (
          h,
          t, {
          required onAddressChanged,
          required onUnauthorized,
          required onReachChanged,
        }) => hub,
        openDemo: () => hub,
      );
      await sessions.addPaired(home, 'tok');
      hub.connect();
      geo = _FakeGeofencer();
      return PresenceReporter(sessions: sessions, prefs: prefs, geofencer: geo);
    }

    tearDown(() => GetIt.I.reset());

    test('drawn at home, where the hub answers on the LAN', () async {
      final reporter = await paired();
      await reporter.setSharing(hub, value: true);
      expect((await reporter.setLocation(hub, value: true)).isOk, isTrue);
      expect(reporter.usesLocation(home.id), isTrue);
      expect(geo.watching[home.id], (38.72, -9.14, HomeFence.defaultRadius));
      final fence = HomeFence.read(prefs, home.id)!;
      expect(fence.hub.id, home.id);
      expect(fence.hub.fingerprint, home.fingerprint);

      // Stopping sharing drops the geofence and its copy of the hub.
      await reporter.setSharing(hub, value: false);
      expect(reporter.usesLocation(home.id), isFalse);
      expect(geo.watching, isEmpty);
      expect(HomeFence.read(prefs, home.id), isNull);
    });

    test('not away from home', () async {
      final reporter = await paired(remote: true);
      final r = await reporter.setLocation(hub, value: true);
      expect(r.failureOrNull?.code, PresenceReporter.notHome);
      expect(geo.watching, isEmpty);
    });

    test('not without location all the time, or a fix', () async {
      final reporter = await paired();
      geo.access = LocationAccess.whileInUse;
      expect(
        (await reporter.setLocation(hub, value: true)).failureOrNull?.code,
        PresenceReporter.locationDenied,
      );
      geo
        ..access = LocationAccess.always
        ..position = null;
      expect(
        (await reporter.setLocation(hub, value: true)).failureOrNull?.code,
        PresenceReporter.noLocation,
      );
      expect(reporter.usesLocation(home.id), isFalse);
      expect(HomeFence.read(prefs, home.id), isNull);

      // Android without Google Location Accuracy has no geofences.
      geo
        ..position = (latitude: 38.72, longitude: -9.14)
        ..watchError = const GeofencesUnavailable();
      expect(
        (await reporter.setLocation(hub, value: true)).failureOrNull?.code,
        PresenceReporter.locationOff,
      );
      expect(HomeFence.read(prefs, home.id), isNull);
    });
  });
}
