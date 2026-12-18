import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/camera_settings_fixtures.dart';
import '../../helpers/fake_live.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

Future<void> frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

void main() {
  late FakeHubRepository hub;
  late FakeLiveEngine engine;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
    hub = fakeHub();
    engine = FakeLiveEngine();
  });
  tearDown(GetIt.I.reset);

  Widget screen(String id) => themedApp(
    BlocProvider(
      create: (_) => startedLive(
        LiveCubit(
          hub: hub,
          engine: engine,
          sharer: RecordingSharer(),
          clock: testClock,
          cameraId: id,
          camera: DemoHub.cameras(testNow).firstWhere((c) => c.id == id),
        ),
      ),
      child: CameraView(hub: hub),
    ),
  );

  testWidgets('the siren never fires on a tap; a full hold sounds it', (
    tester,
  ) async {
    await tester.pumpWidget(screen(DemoHub.livingId));
    await frames(tester);
    final siren = find.byKey(const Key('live.siren'));
    await tester.ensureVisible(siren);
    await frames(tester, 3);

    await tester.tap(siren);
    await frames(tester, 20);
    expect(hub.commands.where((c) => c.$2 is SirenRequest), isEmpty);

    final hold = await tester.startGesture(tester.getCenter(siren));
    await frames(tester, 18);
    await hold.up();
    await frames(tester, 10);
    expect(
      hub.commands.where((c) => c.$2 is SirenRequest).single.$2,
      const SirenRequest.on(),
    );
    expect(find.text('Siren on for 10 s'), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
    await frames(tester, 80);
  });

  // ADR 0048: the video stopped because the phone left the home's Wi-Fi.
  testWidgets("Phone only: a camera out of reach isn't the app failing", (
    tester,
  ) async {
    await registerPhoneOnly();
    await tester.pumpWidget(screen(DemoHub.livingId));
    await frames(tester);
    engine.opened.single.play();
    await frames(tester);
    final camera = DemoHub.cameras(testNow).first;
    // The hub is trying it again (it shows connecting), then the video
    // that froze gives up.
    hub.push(CameraUpdated(camera.copyWith(status: CameraStatus.connecting)));
    await frames(tester);
    engine.opened.single.fail(const AppFailure(FailureKind.offline));
    await frames(tester);
    expect(find.text('Out of reach'), findsWidgets);
    expect(find.text("Camstead couldn't start. Reopen it."), findsNothing);
    // Watching away needs a hub, and See how says what one can be.
    expect(find.text('Live view away needs a hub'), findsOneWidget);
    // …and Hub setup sets one up, from right there (ADR 0103).
    expect(find.byKey(const Key('live.awaySetUpHub')), findsOneWidget);
    await tester.tap(find.byKey(const Key('live.awaySeeHow')));
    await frames(tester, 10);
    expect(
      find.text('Without a hub, cameras work only on your Wi-Fi.'),
      findsOneWidget,
    );
    expect(find.byKey(const Key('needsHub.computer')), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
    await frames(tester);
  });

  testWidgets('the video fades in on the first frame; the status says Live', (
    tester,
  ) async {
    await tester.pumpWidget(screen(DemoHub.livingId));
    await frames(tester);
    expect(find.text('Connecting'), findsOneWidget);
    engine.opened.single.play();
    await frames(tester);
    expect(find.text('Live · Standard'), findsOneWidget);
    final fade = tester.widget<AnimatedOpacity>(
      find.byKey(const Key('live.video')),
    );
    expect(fade.opacity, 1);
    await tester.pumpWidget(const SizedBox());
    await frames(tester);
  });

  testWidgets('answering a ring: talking once the video plays (ADR 0023)', (
    tester,
  ) async {
    late LiveCubit live;
    await tester.pumpWidget(
      themedApp(
        BlocProvider(
          create: (_) => live = startedLive(
            LiveCubit(
              hub: hub,
              engine: engine,
              sharer: RecordingSharer(),
              clock: testClock,
              cameraId: DemoHub.doorId,
              camera: DemoHub.cameras(testNow)
                  .firstWhere((c) => c.id == DemoHub.doorId),
            )..answer(),
          ),
          child: CameraView(hub: hub),
        ),
      ),
    );
    await frames(tester);
    expect(live.state.talking, isFalse);
    engine.opened.single.play();
    await frames(tester);
    expect(live.state.talking, isTrue);
    expect(find.bySemanticsLabel('Stop talking'), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
    await frames(tester);
  });

  /// The demo's Front Door as a tap on its ring opens it (2026-12-17).
  Widget ringing() => BlocProvider(
    create: (_) => startedLive(
      LiveCubit(
        hub: hub,
        engine: engine,
        sharer: RecordingSharer(),
        clock: testClock,
        cameraId: DemoHub.doorId,
        camera: DemoHub.cameras(testNow)
            .firstWhere((c) => c.id == DemoHub.doorId),
      )..ring(),
    ),
    child: CameraView(hub: hub),
  );

  testWidgets('a tapped ring: the door first, the microphone off; Talk talks', (
    tester,
  ) async {
    await tester.pumpWidget(themedApp(ringing()));
    await frames(tester);
    expect(find.byKey(const Key('live.ringBar')), findsOneWidget);
    engine.opened.single.play();
    await frames(tester);
    expect(engine.opened.single.talking, isFalse);
    expect(find.byKey(const Key('live.ringBar')), findsOneWidget);
    await tester.tap(find.byKey(const Key('live.ringTalk')));
    await frames(tester);
    expect(engine.opened.single.talking, isTrue);
    expect(find.byKey(const Key('live.ringBar')), findsNothing);
    expect(find.bySemanticsLabel('Stop talking'), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
    await frames(tester);
  });

  testWidgets('Dismiss on a tapped ring leaves the door, never talking', (
    tester,
  ) async {
    await tester.pumpWidget(
      themedApp(
        Builder(
          builder: (context) => TextButton(
            onPressed: () =>
                Navigator.of(context)
                    .push(MaterialPageRoute<void>(builder: (_) => ringing())),
            child: const Text('Cameras'),
          ),
        ),
      ),
    );
    await tester.tap(find.text('Cameras'));
    await frames(tester);
    engine.opened.single.play();
    await frames(tester);
    await tester.tap(find.byKey(const Key('live.ringDismiss')));
    await frames(tester);
    expect(find.byKey(const Key('live.ringBar')), findsNothing);
    expect(find.text('Cameras'), findsOneWidget);
    expect(engine.opened.single.talking, isFalse);
    await tester.pumpWidget(const SizedBox());
    await frames(tester);
  });

  /// The door's page, in full screen when [full], not ringing yet.
  Widget door({bool pane = false}) {
    final page = BlocProvider(
      create: (_) => startedLive(
        LiveCubit(
          hub: hub,
          engine: engine,
          sharer: RecordingSharer(),
          clock: testClock,
          cameraId: DemoHub.doorId,
          camera: DemoHub.cameras(testNow)
              .firstWhere((c) => c.id == DemoHub.doorId),
        ),
      ),
      child: CameraView(hub: hub),
    );
    return pane ? CsPane(close: ([_]) {}, child: page) : page;
  }

  LiveCubit cubitOf(WidgetTester tester) =>
      BlocProvider.of<LiveCubit>(tester.element(find.byType(CameraView)));

  Future<void> fullScreen(WidgetTester tester) async {
    await tester.tap(find.byKey(const Key('live.fullscreen')).hitTestable());
    await frames(tester);
    expect(find.bySemanticsLabel('Exit full screen'), findsWidgets);
  }

  for (final pane in [false, true]) {
    final where = pane ? 'beside a list' : 'on a phone';
    group('a ring tapped in full screen, $where', () {
      testWidgets('Talk and Dismiss come over the video; Talk talks', (
        tester,
      ) async {
        await tester.pumpWidget(themedApp(door(pane: pane)));
        await frames(tester);
        engine.opened.single.play();
        await frames(tester);
        await fullScreen(tester);
        expect(find.byKey(const Key('live.ringBar')), findsNothing);
        cubitOf(tester).ring();
        await frames(tester);
        expect(find.byKey(const Key('live.ringBar')), findsOneWidget);
        expect(find.byKey(const Key('live.ringDismiss')), findsOneWidget);
        expect(engine.opened.single.talking, isFalse);
        await tester.tap(find.byKey(const Key('live.ringTalk')));
        await frames(tester);
        expect(engine.opened.single.talking, isTrue);
        expect(find.byKey(const Key('live.ringBar')), findsNothing);
        // Still full screen, and it shows the microphone is on.
        expect(find.bySemanticsLabel('Exit full screen'), findsWidgets);
        expect(find.bySemanticsLabel('Stop talking'), findsWidgets);
        await tester.tap(find.bySemanticsLabel('Stop talking').last);
        await frames(tester);
        expect(engine.opened.single.talking, isFalse);
        await tester.pumpWidget(const SizedBox());
        await frames(tester);
      });

      testWidgets('Answer talks at once and shows it', (tester) async {
        await tester.pumpWidget(themedApp(door(pane: pane)));
        await frames(tester);
        engine.opened.single.play();
        await frames(tester);
        await fullScreen(tester);
        cubitOf(tester).answer();
        await frames(tester);
        expect(engine.opened.single.talking, isTrue);
        expect(find.byKey(const Key('live.ringBar')), findsNothing);
        expect(find.bySemanticsLabel('Stop talking'), findsWidgets);
        await tester.pumpWidget(const SizedBox());
        await frames(tester);
      });

      testWidgets('Dismiss hides the bar, the video stays full screen', (
        tester,
      ) async {
        await tester.pumpWidget(
          themedApp(
            Builder(
              builder: (context) => TextButton(
                onPressed: () => Navigator.of(context).push(
                  MaterialPageRoute<void>(builder: (_) => door(pane: pane)),
                ),
                child: const Text('Cameras'),
              ),
            ),
          ),
        );
        await tester.tap(find.text('Cameras'));
        await frames(tester);
        engine.opened.single.play();
        await frames(tester);
        await fullScreen(tester);
        cubitOf(tester).ring();
        await frames(tester);
        await tester.tap(find.byKey(const Key('live.ringDismiss')));
        await frames(tester);
        expect(find.byKey(const Key('live.ringBar')), findsNothing);
        expect(engine.opened.single.talking, isFalse);
        // Not talking, and still the same full screen over the same page.
        expect(find.byType(CameraView), findsOneWidget);
        expect(find.bySemanticsLabel('Exit full screen'), findsWidgets);
        expect(cubitOf(tester).state.ringing, isFalse);
        expect(find.text('Cameras'), findsNothing, reason: 'camera not left');
        // Rung again: the bar is back.
        cubitOf(tester).ring();
        await frames(tester);
        expect(find.byKey(const Key('live.ringBar')), findsOneWidget);
        await tester.pumpWidget(const SizedBox());
        await frames(tester);
      });
    });
  }

  testWidgets('through the helper it says Connecting away from home', (
    tester,
  ) async {
    hub = _AwayHub();
    await tester.pumpWidget(themedApp(ringing()));
    await frames(tester);
    expect(find.text('Connecting away from home'), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
    await frames(tester);
  });

  testWidgets('a speaker in use says Someone else is talking', (tester) async {
    await tester.pumpWidget(screen(DemoHub.doorId));
    await frames(tester);
    engine.opened.single.onStartTalk = () async =>
        const Err(AppFailure(FailureKind.server, code: 'talk_busy'));
    engine.opened.single.play();
    await frames(tester);
    await tester.tap(find.byKey(const Key('live.talk')));
    await frames(tester, 5);
    expect(find.text('Someone else is talking'), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
    await frames(tester, 80);
  });

  testWidgets('a refused microphone: one line, and the way to allow it', (
    tester,
  ) async {
    await tester.pumpWidget(screen(DemoHub.doorId));
    await frames(tester);
    engine.opened.single.onStartTalk = () async =>
        const Err(AppFailure(FailureKind.forbidden, code: 'microphone_denied'));
    engine.opened.single.play();
    await frames(tester);
    await tester.tap(find.byKey(const Key('live.talk')));
    await frames(tester, 5);
    expect(find.text('Allow microphone access'), findsOneWidget);
    expect(find.byKey(const Key('live.micSettings')), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
    await frames(tester, 80);
  });

  testWidgets(
    'Record says Starting until the hub captures, then counts; HD waits',
    (tester) async {
      tester.view.physicalSize = const Size(1170, 2532);
      tester.view.devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      hub.captureAfter = const Duration(minutes: 1); // the test says when
      await tester.pumpWidget(screen(DemoHub.livingId));
      await frames(tester);
      engine.opened.single.play();
      await frames(tester);
      final record = find.byKey(const Key('live.record'));
      await tester.ensureVisible(record);
      await tester.tap(record);
      await frames(tester, 3);
      expect(find.text('Starting…'), findsOneWidget);
      expect(find.text('Cancel'), findsOneWidget);
      expect(find.textContaining('Recording ·'), findsNothing);
      // Back up to the picture (the presets under the joystick make the
      // page long enough to scroll it away).
      await tester.drag(find.byType(Scrollable).first, const Offset(0, 2000));
      await frames(tester);
      expect(
        tester.widget<CsPressable>(find.byKey(const Key('live.hd'))).onTap,
        isNull,
        reason: 'HD waits for the recording',
      );

      final live = tester.element(find.byType(CameraView)).read<LiveCubit>();
      hub.capture(live.state.recording.clip!.id);
      await frames(tester, 3);
      expect(find.text('Starting…'), findsNothing);
      expect(find.text('Recording · 0:00'), findsOneWidget);
      expect(find.text('Stop recording'), findsOneWidget);

      await tester.tap(record);
      await frames(tester, 5);
      expect(find.text('Saved to History'), findsOneWidget);
      await tester.pumpWidget(const SizedBox());
      await hub.dispose();
      await frames(tester, 80);
    },
  );

  testWidgets(
    'no joystick or siren for a camera without them; offline says so',
    (tester) async {
      await tester.pumpWidget(screen(DemoHub.doorId));
      await frames(tester);
      expect(find.byKey(const Key('live.joystick')), findsNothing);
      expect(find.byKey(const Key('live.siren')), findsNothing);
      await tester.pumpWidget(const SizedBox());
      await frames(tester);
      await tester.pumpWidget(screen(DemoHub.garageId));
      await frames(tester);
      expect(find.text('Camera is offline'), findsWidgets);
      expect(find.byKey(const Key('live.retry')), findsOneWidget);
      await tester.pumpWidget(const SizedBox());
      await frames(tester);
    },
  );

  // v1 review, finding 12.
  group('recent events', () {
    Widget routed(String id, List<String> opened) => themedRouterApp(
      GoRouter(
        routes: [
          GoRoute(
            path: '/',
            builder: (_, _) => Scaffold(
              body: BlocProvider(
                create: (_) => startedLive(
                  LiveCubit(
                    hub: hub,
                    engine: engine,
                    sharer: RecordingSharer(),
                    clock: testClock,
                    cameraId: id,
                    camera: DemoHub.cameras(testNow)
                        .firstWhere((c) => c.id == id),
                  ),
                ),
                child: CameraView(hub: hub),
              ),
            ),
          ),
          GoRoute(
            path: '/history',
            builder: (_, state) {
              opened.add(state.uri.toString());
              return const Text('history');
            },
          ),
        ],
      ),
    );

    testWidgets("See all opens History showing this camera's events", (
      tester,
    ) async {
      final opened = <String>[];
      final id = DemoHub.events(testNow).first.cameraId;
      await tester.pumpWidget(routed(id, opened));
      await frames(tester);
      final seeAll = find.byKey(const Key('live.seeAll'));
      await tester.dragUntilVisible(
        seeAll,
        find.byType(CustomScrollView).first,
        const Offset(0, -200),
      );
      await frames(tester, 3);
      await tester.tap(seeAll);
      await frames(tester);
      expect(opened, [AppRoutes.historyOf(id)]);
      expect(find.byKey(const Key('live.noEvents')), findsNothing);
      await tester.pumpWidget(const SizedBox());
      await frames(tester);
    });

    testWidgets('a camera with none says No events yet', (tester) async {
      hub = FakeHubRepository(
        clock: testClock,
        bundle: DiskBundle(),
        events: const [],
      );
      await tester.pumpWidget(
        routed(DemoHub.events(testNow).first.cameraId, []),
      );
      await frames(tester);
      final none = find.byKey(const Key('live.noEvents'));
      await tester.dragUntilVisible(
        none,
        find.byType(CustomScrollView).first,
        const Offset(0, -200),
      );
      expect(find.text('No events yet'), findsOneWidget);
      expect(find.byKey(const Key('live.seeAll')), findsNothing);
      await tester.pumpWidget(const SizedBox());
      await frames(tester);
    });
  });
}

LiveCubit startedLive(LiveCubit c) {
  unawaited(c.start());
  return c;
}

/// Reaching the hub through the helper (away from home).
class _AwayHub extends FakeHubRepository {
  _AwayHub() : super(clock: testClock);
  @override
  HubRoute get route => HubRoute.relay;
}
