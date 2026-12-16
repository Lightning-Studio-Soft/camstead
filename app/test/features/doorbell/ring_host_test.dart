import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/features/doorbell/presentation/cubit/ring_cubit.dart';
import 'package:camstead/features/doorbell/presentation/widgets/ring_host.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

Future<void> frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

void main() {
  late RingCubit cubit;
  late FakeHubRepository hub;
  late List<DoorbellRing> answered;
  late List<String> cleared;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
    final sessions = GetIt.I<HubSessions>();
    await sessions.startDemo();
    hub = sessions.active! as FakeHubRepository;
    answered = [];
    cleared = [];
    cubit = RingCubit(
      sessions: sessions,
      clearAlert: (hubId, eventId) async => cleared.add(eventId),
    )..start();
  });
  tearDown(() async {
    await cubit.close();
    await GetIt.I.reset();
  });

  Widget app({bool reduce = false}) => themedApp(
    Builder(
      builder: (context) => MediaQuery(
        data: MediaQuery.of(context).copyWith(disableAnimations: reduce),
        child: RingHost(
          cubit: cubit,
          onAnswer: answered.add,
          child: const Scaffold(body: Center(child: Text('Cameras'))),
        ),
      ),
    ),
  );

  testWidgets('a ring drops in; Answer opens its camera', (tester) async {
    await tester.pumpWidget(app());
    expect(find.byKey(const Key('ring.sheet')), findsNothing);
    await tester.runAsync(() async {
      hub.ring();
      await Future<void>.delayed(const Duration(milliseconds: 100));
    });
    await frames(tester);
    expect(find.byKey(const Key('ring.sheet')), findsOneWidget);
    expect(find.text("Someone's at the door"), findsOneWidget);
    expect(find.text('Front Door'), findsOneWidget);
    expect(find.byKey(const Key('ring.quiet')), findsNothing);
    expect(find.text('Cameras'), findsOneWidget, reason: 'the app stays');

    await tester.tap(find.byKey(const Key('ring.answer')));
    await frames(tester);
    expect(answered.single.cameraId, DemoHub.doorId);
    expect(cleared, hasLength(1));
    expect(find.byKey(const Key('ring.sheet')), findsNothing);
  });

  testWidgets('Dismiss sends it away without opening anything', (tester) async {
    await tester.pumpWidget(app());
    await tester.runAsync(() async {
      hub.ring();
      await Future<void>.delayed(const Duration(milliseconds: 50));
    });
    await frames(tester);
    await tester.tap(find.byKey(const Key('ring.dismiss')));
    await frames(tester);
    expect(find.byKey(const Key('ring.sheet')), findsNothing);
    expect(answered, isEmpty);
    expect(cleared, hasLength(1));
  });

  testWidgets('quiet hours: it says so, and the bell stays still', (
    tester,
  ) async {
    await tester.pumpWidget(app());
    await tester.runAsync(() async {
      hub.ring(quiet: true);
      await Future<void>.delayed(const Duration(milliseconds: 50));
    });
    await frames(tester);
    expect(find.byKey(const Key('ring.quiet')), findsOneWidget);
    expect(find.text('Quiet hours: no sound'), findsOneWidget);
    // No endless swing: the screen settles.
    await tester.pumpAndSettle();
  });

  testWidgets('reduce motion: a cross-fade and a still bell', (tester) async {
    await tester.pumpWidget(app(reduce: true));
    await tester.runAsync(() async {
      hub.ring();
      await Future<void>.delayed(const Duration(milliseconds: 50));
    });
    await tester.pump();
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('ring.sheet')), findsOneWidget);
  });
}
