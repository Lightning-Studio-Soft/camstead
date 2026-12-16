import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/cameras/data/camera_cache.dart';
import 'package:camstead/features/cameras/presentation/cubit/cameras_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/cameras_screen.dart';
import 'package:camstead/features/live/data/demo_live_engine.dart';
import 'package:camstead/features/live/data/live_grid_store.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/live/domain/live_grid.dart';
import 'package:camstead/features/live/live_module.dart';
import 'package:camstead/features/live/presentation/cubit/live_grid_cubit.dart';
import 'package:camstead/features/live/presentation/screens/live_grid_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_live.dart';
import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';

Future<void> frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

/// A demo hub whose live view can be turned off for this phone.
class _LiveOffHub extends FakeHubRepository {
  _LiveOffHub() : super(clock: testClock, bundle: DiskBundle());

  @override
  DevicePermissions get permissions => const DevicePermissions(live: false);
}

void main() {
  late FakeHubRepository hub;
  late FakeLiveEngine engine;
  late MemoryLiveGridStore store;
  late LiveGridCubit cubit;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
    hub = fakeHub();
    engine = FakeLiveEngine();
    store = MemoryLiveGridStore();
    cubit = LiveGridCubit(hub: hub, engine: engine, store: store);
  });
  tearDown(GetIt.I.reset);

  void phoneSized(WidgetTester tester) {
    tester.view
      ..physicalSize = const Size(390 * 3, 844 * 3)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
  }

  GoRouter router() => GoRouter(
    initialLocation: '/grid',
    routes: [
      GoRoute(
        path: '/grid',
        builder: (_, _) => BlocProvider(
          create: (_) {
            unawaited(cubit.start());
            return cubit;
          },
          child: const LiveGridView(),
        ),
      ),
      GoRoute(
        path: '/camera/:id',
        builder: (_, s) =>
            Scaffold(body: Text('camera ${s.pathParameters['id']}')),
      ),
    ],
  );

  /// Plays every session still connecting, until none is.
  Future<void> playAll(WidgetTester tester) async {
    while (engine.opened.any((s) => s.phase.value == LivePhase.connecting)) {
      engine.opened
          .firstWhere((s) => s.phase.value == LivePhase.connecting)
          .play();
      await tester.pump();
    }
    await frames(tester, 3);
  }

  testWidgets('tiles play two at a time; a tile opens its live view, which '
      'pauses the grid, and back plays it again', (tester) async {
    phoneSized(tester);
    final r = router();
    await tester.pumpWidget(themedRouterApp(r));
    await frames(tester, 3);
    expect(engine.opened, hasLength(2));
    await playAll(tester);
    // The garage is offline: three sessions, one calm tile.
    expect(engine.opened, hasLength(3));
    expect(
      find.byKey(const Key('grid.state.${DemoHub.garageId}')),
      findsOneWidget,
    );
    expect(find.text('Offline'), findsOneWidget);
    expect(find.text('4 cameras · Sound off'), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey('grid.tile.${DemoHub.doorId}')));
    await frames(tester, 6);
    expect(find.text('camera ${DemoHub.doorId}'), findsOneWidget);
    expect(cubit.state.paused, isTrue);
    expect(engine.opened.every((s) => s.closed), isTrue);

    r.pop();
    await frames(tester, 6);
    expect(cubit.state.paused, isFalse);
    expect(engine.opened, hasLength(5), reason: 'two at a time again');
    await tester.pumpWidget(const SizedBox());
    await frames(tester, 5);
  });

  testWidgets("demo mode: every tile plays the demo's picture, the offline "
      'garage says so', (tester) async {
    phoneSized(tester);
    cubit = LiveGridCubit(hub: hub, engine: DemoLiveEngine(hub), store: store);
    await tester.pumpWidget(themedRouterApp(router()));
    await frames(tester, 30);
    expect(cubit.state.tiles.map((t) => t.status), [
      TileStatus.live,
      TileStatus.live,
      TileStatus.live,
      TileStatus.offline,
    ]);
    expect(find.byKey(const Key('grid.video')), findsNWidgets(3));
    await tester.pumpWidget(const SizedBox());
    await frames(tester, 5);
  });

  testWidgets('in the background the sessions end; in front they start '
      'again', (tester) async {
    phoneSized(tester);
    await tester.pumpWidget(themedRouterApp(router()));
    await frames(tester, 3);
    await playAll(tester);
    final binding = tester.binding;
    [
      AppLifecycleState.inactive,
      AppLifecycleState.hidden,
      AppLifecycleState.paused,
    ].forEach(binding.handleAppLifecycleStateChanged);
    await frames(tester, 3);
    expect(cubit.state.paused, isTrue);
    expect(engine.opened.every((s) => s.closed), isTrue);
    [
      AppLifecycleState.hidden,
      AppLifecycleState.inactive,
      AppLifecycleState.resumed,
    ].forEach(binding.handleAppLifecycleStateChanged);
    await frames(tester, 3);
    expect(cubit.state.paused, isFalse);
    expect(engine.opened.where((s) => !s.closed), hasLength(2));
    await tester.pumpWidget(const SizedBox());
    await frames(tester, 5);
  });

  testWidgets('pick cameras: one taken out, the order kept for this hub', (
    tester,
  ) async {
    phoneSized(tester);
    await tester.pumpWidget(themedRouterApp(router()));
    await frames(tester, 3);
    await tester.tap(find.byKey(const Key('grid.pick')));
    await frames(tester, 6);
    expect(find.text('Grid cameras'), findsOneWidget);
    expect(find.text('Up to 4 cameras'), findsOneWidget);
    // The grid is still on screen above the sheet: it plays on.
    expect(cubit.state.paused, isFalse);
    expect(engine.opened.where((s) => !s.closed), hasLength(2));
    await tester.tap(
      find.byKey(const ValueKey('grid.picked.${DemoHub.livingId}')),
    );
    await tester.pump();
    // Out of the grid, among the others now.
    expect(
      find.byKey(const ValueKey('grid.other.${DemoHub.livingId}')),
      findsOneWidget,
    );
    await tester.tap(find.byKey(const Key('grid.pickDone')));
    await frames(tester, 6);
    expect(cubit.state.selection, [
      DemoHub.doorId,
      DemoHub.yardId,
      DemoHub.garageId,
    ]);
    expect(store.saved[DemoHub.hubId], cubit.state.selection);
    expect(find.text('3 cameras · Sound off'), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
    await frames(tester, 5);
  });

  group('the cameras tab', () {
    Future<void> pumpCameras(WidgetTester tester, FakeHubRepository hub) async {
      phoneSized(tester);
      final prefs = GetIt.I<LocalPrefs>();
      final theme = await tester.runAsync(() => themeCubit(prefs));
      await tester.pumpWidget(
        themedApp(
          providers: [
            BlocProvider<ThemeCubit>.value(value: theme!),
            BlocProvider<CamerasCubit>(
              create: (_) {
                final c = CamerasCubit(
                  hub: hub,
                  cache: MemoryCameraCache(),
                  clock: testClock,
                );
                unawaited(c.start());
                return c;
              },
            ),
          ],
          const CamerasView(),
        ),
      );
      await frames(tester, 5);
    }

    testWidgets('has the live grid with two cameras or more', (tester) async {
      await pumpCameras(tester, hub);
      expect(find.byKey(const Key('cameras.grid')), findsOneWidget);
      await tester.pumpWidget(const SizedBox());
      await frames(tester, 3);
    });

    testWidgets('hides it when live view is off for this phone', (
      tester,
    ) async {
      await pumpCameras(tester, _LiveOffHub());
      expect(find.byKey(const Key('cameras.add')), findsOneWidget);
      expect(find.byKey(const Key('cameras.grid')), findsNothing);
      await tester.pumpWidget(const SizedBox());
      await frames(tester, 3);
    });
  });

  testWidgets('the screen sizes its grid for the device: 9 on a tablet', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(820 * 2, 1180 * 2)
      ..devicePixelRatio = 2;
    addTearDown(tester.view.reset);
    await tester.runAsync(() => GetIt.I<HubSessions>().startDemo());
    LiveGridCubit? built;
    // The screen asks GetIt with the device's size.
    GetIt.I.registerFactoryParam<LiveGridCubit, LiveGridArgs, void>(
      (args, _) => built = LiveGridCubit(
        hub: args.hub,
        engine: engine,
        store: store,
        maxTiles: args.maxTiles,
      ),
    );
    await tester.pumpWidget(themedApp(const LiveGridScreen()));
    await frames(tester, 3);
    expect(built?.state.maxTiles, 9);
    expect(engine.opened, hasLength(2));
    await tester.pumpWidget(const SizedBox());
    await frames(tester, 3);
  });
}
