import 'dart:convert';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/core/push/socket_alerts.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';

/// ADR 0109: a computer's alerts come from the hub's live updates, as the
/// hub marks them (`notify`); the app adds no rule of its own.
void main() {
  late AppDatabase db;
  late HubSessions sessions;
  late List<FakeHubRepository> hubs;
  late RecordingAlertSink sink;
  late List<PushOpen> opened;
  late SocketAlerts alerts;

  HubEvent event(String kind, {String id = 'e1'}) => HubEvent(
    id: id,
    cameraId: DemoHub.livingId,
    kind: kind,
    startedAt: testNow,
    hasSnapshot: false,
  );

  Future<void> settle() => Future<void>.delayed(Duration.zero);

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    db = AppDatabase.memory();
    hubs = [];
    opened = [];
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
    sink = RecordingAlertSink();
    alerts = SocketAlerts(sessions: sessions, sink: sink, onTap: opened.add);
    await alerts.start();
  });

  tearDown(() async {
    await alerts.dispose();
    await db.close();
  });

  test('an event the hub marks shows, as a sentence with its camera', () async {
    hubs.last.push(EventArrived(event('person'), notify: true));
    await settle();
    expect(sink.shown, hasLength(1));
    final a = sink.shown.single;
    expect(a.title, 'Living Room saw someone');
    expect(a.body, '', reason: 'the title names the camera');
    expect(a.ring, isFalse);
    expect(a.id, PushDelivery.notificationId(DemoHub.hubId, 'e1'));
    final open = PushOpen.parse(a.payload!);
    expect(open, isA<OpenEvent>());
    expect((open! as OpenEvent).event.id, 'e1');
  });

  test('an event without notify, or its later updates, show nothing', () async {
    hubs.last
      ..push(EventArrived(event('person')))
      ..push(EventArrived(event('motion', id: 'e2')));
    await settle();
    expect(sink.shown, isEmpty);
  });

  test('a ring shows, quiet in quiet hours, and opens its camera', () async {
    hubs.last
      ..push(
        RingArrived(
          event('visitor', id: 'r1'),
          cameraName: 'Front Door',
          notify: true,
        ),
      )
      ..push(
        RingArrived(
          event('visitor', id: 'r2'),
          cameraName: 'Front Door',
          quiet: true,
          notify: true,
        ),
      );
    await settle();
    expect(sink.shown.map((a) => (a.title, a.body, a.quiet, a.ring)), [
      ('Someone rang Front Door', '', false, true),
      ('Someone rang Front Door', '', true, true),
    ]);
    expect(PushOpen.parse(sink.shown.first.payload!), isA<AnswerRing>());
  });

  test('someone asking to join shows, and opens the requests', () async {
    hubs.last.push(
      PairRequestArrived(
        PairRequestInfo(
          id: 'q1',
          deviceName: 'Ana’s laptop',
          platform: 'desktop',
          requestedAt: testNow,
          expiresAt: testNow.add(const Duration(days: 1)),
        ),
      ),
    );
    await settle();
    final a = sink.shown.single;
    expect((a.title, a.body), ('Wants to join', 'Ana’s laptop'));
    expect(jsonDecode(a.payload!), {
      'hubId': DemoHub.hubId,
      'open': PushDelivery.openPairRequests,
    });
    expect(PushOpen.parse(a.payload!), isA<OpenPairRequests>());
  });

  test('the demo asks no permission to alert', () {
    expect(sink.asked, 0);
  });

  test('a tap reaches onTap', () async {
    sink.tap!(const OpenPairRequests(DemoHub.hubId));
    expect(opened, hasLength(1));
  });

  test('another hub (leaving demo) is followed, the old one dropped', () async {
    final old = hubs.last;
    await sessions.leaveDemo();
    await sessions.startDemo();
    await settle();
    old.push(EventArrived(event('person'), notify: true));
    hubs.last.push(EventArrived(event('person', id: 'e9'), notify: true));
    await settle();
    expect(sink.shown.map((a) => a.id), [
      PushDelivery.notificationId(DemoHub.hubId, 'e9'),
    ]);
  });
}
