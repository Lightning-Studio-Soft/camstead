import 'dart:async';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/doorbell/presentation/cubit/ring_cubit.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';

void main() {
  late AppDatabase db;
  late HubSessions sessions;
  late List<FakeHubRepository> hubs;
  late List<(String, String)> cleared;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    db = AppDatabase.memory();
    hubs = [];
    cleared = [];
    sessions = HubSessions(
      store: HubStore(dao: db.hubsDao, secrets: MemorySecretStore()),
      prefs: await LocalPrefs.open(),
      open: (
        h,
        t, {
        required onAddressChanged,
        required onUnauthorized,
        required onReachChanged,
      }) => throw UnimplementedError(),
      openDemo: () {
        final hub = fakeHub();
        hubs.add(hub);
        return hub;
      },
    );
    await sessions.startDemo();
  });

  tearDown(() => db.close());

  RingCubit cubit({Duration ringFor = const Duration(seconds: 30)}) =>
      RingCubit(
        sessions: sessions,
        ringFor: ringFor,
        clearAlert: (hubId, eventId) async => cleared.add((hubId, eventId)),
      )..start();

  blocTest<RingCubit, RingState>(
    'a ring on the active hub shows, then its picture',
    build: cubit,
    act: (c) async {
      hubs.last.ring();
      await Future<void>.delayed(const Duration(milliseconds: 50));
    },
    verify: (c) {
      final ring = c.state.ring!;
      expect(ring.cameraId, DemoHub.doorId);
      expect(ring.cameraName, 'Front Door');
      expect(ring.hubId, DemoHub.hubId);
      expect(ring.quiet, isFalse);
      expect(c.state.picture, isNotNull, reason: 'what the camera sees');
    },
  );

  test('a visitor the hub held back shows nothing', () async {
    final c = cubit();
    hubs.last.inventEvent(cameraId: DemoHub.doorId, kind: 'visitor');
    await Future<void>.delayed(Duration.zero);
    expect(c.state.ring, isNull);
    await c.close();
  });

  test('quiet hours: the ring says so', () async {
    final c = cubit();
    hubs.last.ring(quiet: true);
    await Future<void>.delayed(Duration.zero);
    expect(c.state.ring!.quiet, isTrue);
    await c.close();
  });

  test('answer opens the camera once and clears the alert', () async {
    final c = cubit();
    hubs.last.ring();
    await Future<void>.delayed(Duration.zero);
    final ring = c.state.ring!;
    c.answer();
    expect(c.state.ring, isNull);
    expect(c.state.effect, RingEffect.answer);
    expect(c.state.answered, ring);
    expect(cleared, [(DemoHub.hubId, ring.event.id)]);
    // Nothing left to answer: no second effect.
    final id = c.state.effectId;
    c
      ..answer()
      ..dismiss();
    expect(c.state.effectId, id);
    await c.close();
  });

  test('dismiss hides it and clears the alert; the event stays', () async {
    final c = cubit();
    hubs.last.ring();
    await Future<void>.delayed(Duration.zero);
    final ring = c.state.ring!;
    c.dismiss();
    expect(c.state.ring, isNull);
    expect(c.state.effect, isNull);
    expect(cleared, [(DemoHub.hubId, ring.event.id)]);
    final events = (await hubs.last.events(limit: 5)).valueOrNull!.events;
    expect(events.map((e) => e.id), contains(ring.event.id));
    await c.close();
  });

  test('answered from its system alert: the sheet goes, no effect', () async {
    final c = cubit();
    hubs.last.ring();
    await Future<void>.delayed(Duration.zero);
    final ring = c.state.ring!;
    c.handled('another event');
    expect(c.state.ring, ring);
    c.handled(ring.event.id);
    expect(c.state.ring, isNull);
    expect(c.state.effect, isNull);
    await c.close();
  });

  test('a ring nobody answers goes away after ringFor', () {
    fakeAsync((async) {
      final c = cubit(ringFor: const Duration(seconds: 30));
      hubs.last.ring();
      async.flushMicrotasks();
      expect(c.state.ring, isNotNull);
      async.elapse(const Duration(seconds: 29));
      expect(c.state.ring, isNotNull);
      // A second press restarts the clock.
      hubs.last.ring();
      async
        ..flushMicrotasks()
        ..elapse(const Duration(seconds: 29));
      expect(c.state.ring, isNotNull);
      async.elapse(const Duration(seconds: 2));
      expect(c.state.ring, isNull);
      expect(cleared, isEmpty, reason: 'the system alert stays: missed');
      unawaited(c.close());
    });
  });

  test('switching hub drops the ring and follows the new hub', () async {
    final c = cubit();
    hubs.last.ring();
    await Future<void>.delayed(Duration.zero);
    expect(c.state.ring, isNotNull);
    final old = hubs.last;
    await sessions.leaveDemo();
    await sessions.startDemo();
    expect(hubs.last, isNot(same(old)));
    expect(c.state.ring, isNull);
    old.push(
      RingArrived(
        (await old.events(limit: 1)).valueOrNull!.events.first,
        cameraName: 'Old',
      ),
    );
    await Future<void>.delayed(Duration.zero);
    expect(c.state.ring, isNull, reason: 'not the active hub');
    hubs.last.ring();
    await Future<void>.delayed(Duration.zero);
    expect(c.state.ring?.cameraName, 'Front Door');
    await c.close();
  });
}
