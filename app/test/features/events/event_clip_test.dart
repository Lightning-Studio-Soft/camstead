import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/router/route_args.dart';
import 'package:camstead/features/events/presentation/cubit/event_detail_cubit.dart';
import 'package:camstead/features/events/presentation/screens/event_detail_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_video.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// An event's clip plays with History's controls, and Open clip shows it
/// in History's player (2026-12-10).
void main() {
  late FakeHubRepository hub;
  late FakeVideoPlatform video;
  final event = DemoHub.events(testNow).firstWhere((e) => e.hasClip);

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
    hub = fakeHub();
    video = FakeVideoPlatform.install();
  });
  tearDown(GetIt.I.reset);

  Future<void> frames(WidgetTester t, [int n = 12]) async {
    for (var i = 0; i < n; i++) {
      await t.pump(const Duration(milliseconds: 100));
    }
  }

  /// The event screen on a router whose `/clip/:id` records what it got.
  Future<List<Object?>> open(WidgetTester tester, {HubEvent? shown}) async {
    tester.view
      ..physicalSize = const Size(390, 1200)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final opened = <Object?>[];
    final router = GoRouter(
      routes: [
        GoRoute(
          path: '/',
          builder: (_, _) => BlocProvider(
            create: (_) => EventDetailCubit(
              hub: hub,
              thumbs: GetIt.I(),
              event: shown ?? event,
            )..start().ignore(),
            child: EventDetailView(hub: hub, heroScope: 'test'),
          ),
        ),
        GoRoute(
          path: '/clip/:id',
          builder: (_, s) {
            opened.add(s.extra);
            return const Scaffold(body: Text('player'));
          },
        ),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(themedRouterApp(router));
    await frames(tester);
    return opened;
  }

  // The owner, 2026-12-15: an alert opened as it came kept its bare page.
  testWidgets("an alert's page left open gets its picture and Play", (
    tester,
  ) async {
    final started = HubEvent(
      id: event.id,
      cameraId: event.cameraId,
      kind: event.kind,
      startedAt: event.startedAt,
      hasSnapshot: false,
    );
    hub.push(EventArrived(started));
    await open(tester, shown: started);
    expect(find.byKey(const ValueKey('none')), findsOneWidget);
    expect(find.byKey(const Key('event.play')), findsNothing);
    expect(find.text('Now'), findsOneWidget);

    hub.push(EventArrived(event));
    await frames(tester);
    expect(find.byKey(const ValueKey('img')), findsOneWidget);
    expect(find.byKey(const ValueKey('none')), findsNothing);
    expect(find.byKey(const Key('event.play')), findsOneWidget);
    expect(find.text('Now'), findsNothing);
  });

  testWidgets('Play shows the scrubber, pause and 1×/2×; it seeks', (
    tester,
  ) async {
    await open(tester);
    expect(find.byKey(const Key('clip.scrubber')), findsNothing);
    await tester.tap(find.byKey(const Key('event.play')));
    await frames(tester, 40);
    expect(find.byKey(const Key('event.clip')), findsOneWidget);
    expect(find.byKey(const Key('clip.scrubber')), findsOneWidget);
    expect(find.byKey(const Key('clip.speed')), findsOneWidget);
    expect(find.bySemanticsLabel('Pause'), findsOneWidget);

    await tester.tap(find.byKey(const Key('clip.play')));
    await frames(tester, 3);
    expect(find.bySemanticsLabel('Play'), findsOneWidget);

    final bar = tester.getRect(find.byKey(const Key('clip.scrubber')));
    await tester.tapAt(bar.centerRight - const Offset(2, 0));
    await frames(tester, 3);
    expect(video.calls.any((c) => c.startsWith('seek ')), isTrue);

    await tester.tap(find.byKey(const Key('clip.speed')));
    await frames(tester, 3);
    expect(find.text('2×'), findsOneWidget);
    // Paused, the speed applies when it plays again.
    await tester.tap(find.byKey(const Key('clip.play')));
    await frames(tester, 3);
    expect(video.calls, contains('speed 2.0'));
  });

  testWidgets("Open clip shows History's player with the event's clip", (
    tester,
  ) async {
    final opened = await open(tester);
    await tester.tap(find.byKey(const Key('event.expand')));
    await frames(tester);
    expect(find.text('player'), findsOneWidget);
    final args = opened.single! as ClipRouteArgs;
    expect(args.clip.id, event.clipId);
    expect(args.cameraName, isNotEmpty);
    expect(args.clip, isA<HubClip>());
  });
}
