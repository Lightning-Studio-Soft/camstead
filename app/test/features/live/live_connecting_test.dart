import 'dart:async';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_live.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

Future<void> frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

/// The spinner over the video while the page waits for it (2026-12-20).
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

  final spinner = find.byKey(const Key('live.spinner'));
  final words = find.byKey(const Key('live.connectingText'));

  final picture = assetBytes('assets/demo/door_person.png');

  Widget door({bool ring = false, bool withPicture = false}) => themedApp(
    BlocProvider(
      create: (_) {
        final c = _Freezable(
          hub: hub,
          engine: engine,
          sharer: RecordingSharer(),
          clock: testClock,
          cameraId: DemoHub.doorId,
          placeholder: withPicture ? picture : null,
          camera: DemoHub.cameras(testNow)
              .firstWhere((c) => c.id == DemoHub.doorId),
        );
        if (ring) c.ring();
        return startedLive(c);
      },
      child: CameraView(hub: hub),
    ),
  );

  Future<void> close(WidgetTester tester) async {
    await tester.pumpWidget(const SizedBox());
    await frames(tester);
  }

  testWidgets('a spinner and the words, once, until the first frame', (
    tester,
  ) async {
    // The camera has no picture yet: the card is in the middle.
    hub = _NoPicture();
    await tester.pumpWidget(door());
    await frames(tester);
    expect(spinner, findsOneWidget);
    // Said under the spinner, not again in the title bar.
    expect(find.text('Connecting'), findsOneWidget);
    expect(
      find.descendant(
        of: find.byKey(const Key('live.connecting')),
        matching: find.text('Connecting'),
      ),
      findsOneWidget,
    );
    // Centred over the video.
    final stage = tester.getRect(find.byKey(const Key('live.connecting')));
    expect(tester.getCenter(spinner).dx, closeTo(stage.center.dx, 1));
    engine.opened.single.play();
    await frames(tester);
    expect(spinner, findsNothing);
    expect(find.text('Live · Standard'), findsOneWidget);
    await close(tester);
  });

  testWidgets('it comes again when the video is opened again', (tester) async {
    await tester.pumpWidget(door());
    await frames(tester);
    engine.opened.single.fail(const AppFailure(FailureKind.offline));
    await frames(tester);
    expect(spinner, findsNothing);
    await tester.tap(find.byKey(const Key('live.retry')).first);
    await frames(tester, 3);
    expect(spinner, findsOneWidget);
    await close(tester);
  });

  testWidgets('never over a failure, and the title bar says the failure', (
    tester,
  ) async {
    await tester.pumpWidget(door());
    await frames(tester);
    engine.opened.single.fail(const AppFailure(FailureKind.offline));
    await frames(tester);
    expect(spinner, findsNothing);
    expect(find.byKey(const Key('live.failureText')), findsOneWidget);
    await close(tester);
  });

  testWidgets('never over the privacy panel', (tester) async {
    await tester.pumpWidget(door());
    await frames(tester);
    hub.push(
      CameraUpdated(
        DemoHub.cameras(testNow)
            .firstWhere((c) => c.id == DemoHub.doorId)
            .copyWith(status: CameraStatus.privacy),
      ),
    );
    await frames(tester);
    expect(find.byKey(const Key('live.privacyPanel')), findsOneWidget);
    expect(spinner, findsNothing);
    await close(tester);
  });

  testWidgets("the words are the spinner's label for a screen reader", (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    await tester.pumpWidget(door());
    await frames(tester);
    expect(find.bySemanticsLabel('Connecting'), findsOneWidget);
    handle.dispose();
    await close(tester);
  });

  group('over a picture, one small pill near the bottom', () {
    final pill = find.byKey(const Key('live.waitingPill'));
    final stage = find.byKey(const Key('live.connecting'));

    // Clear of the buttons along the bottom, the badges at the top, and
    // Talk and Dismiss, in the page and in full screen, at any text.
    for (final (name, size, scale, full, ring) in [
      ('page', const Size(390, 844), 1.0, false, false),
      ('page at 2x text', const Size(390, 844), 2.0, false, false),
      ('page with a ring', const Size(390, 844), 1.0, false, true),
      ('page with a ring at 2x text', const Size(390, 844), 2.0, false, true),
      ('full screen', const Size(844, 390), 1.0, true, false),
      ('full screen at 2x text', const Size(844, 390), 2.0, true, false),
      ('full screen with a ring', const Size(844, 390), 1.0, true, true),
      ('full screen with a ring at 2x', const Size(844, 390), 2.0, true, true),
      // A small phone on its side: Talk and Dismiss cover the video's own
      // buttons, and little of the picture is left.
      ('small, page with a ring', const Size(667, 375), 1.0, false, true),
      ('small, page with a ring at 2x', const Size(667, 375), 2.0, false, true),
      ('small, full screen, ring, 2x', const Size(667, 375), 2.0, true, true),
      // Too short for both at large text: the pill keeps three quarters of
      // its size and the badges sit over its top.
      (
        '360 high, page with a ring at 2x',
        const Size(640, 360),
        2.0,
        false,
        true,
      ),
      (
        '360 high, page with a ring at 3x',
        const Size(640, 360),
        3.0,
        false,
        true,
      ),
    ]) {
      testWidgets(name, (tester) async {
        tester.view
          ..physicalSize = const Size(390, 844)
          ..devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        addTearDown(tester.platformDispatcher.clearAllTestValues);
        await tester.pumpWidget(door(ring: ring, withPicture: true));
        await frames(tester);
        if (full) {
          await tester.tap(
            find.byKey(const Key('live.fullscreen')).hitTestable(),
          );
          await frames(tester);
        }
        tester.view.physicalSize = size;
        tester.platformDispatcher.textScaleFactorTestValue = scale;
        await frames(tester);
        expect(pill, findsOneWidget);
        expect(find.byKey(const Key('live.connectingText')), findsOneWidget);
        final box = tester.getRect(pill);
        final video = tester.getRect(stage);
        expect(video.contains(box.topLeft), isTrue, reason: 'inside the video');
        expect(video.contains(box.bottomRight), isTrue);
        expect(box.center.dx, closeTo(video.center.dx, 1));
        final natural = 20 * scale + 16;
        // Near the bottom of what shows of the picture, not over its middle.
        final shownBottom = ring
            ? math.min(
                video.bottom,
                tester.getRect(find.byKey(const Key('live.ringBar'))).top,
              )
            : video.bottom;
        // (Where the pill takes most of what shows, there is no middle.)
        if (shownBottom - video.top >= 2 * (20 * scale + 16)) {
          expect(
            box.center.dy,
            greaterThan(video.top + (shownBottom - video.top) / 2),
          );
        }
        for (final key in ['live.fullscreen', 'live.sound', 'live.talk']) {
          final button = find.byKey(Key(key));
          if (button.evaluate().isEmpty) continue;
          // Under Talk and Dismiss: not there to be covered.
          if (ring &&
              tester.getRect(button).top >=
                  tester.getRect(find.byKey(const Key('live.ringBar'))).top) {
            continue;
          }
          expect(
            box.bottom,
            lessThanOrEqualTo(tester.getRect(button).top + 0.5),
            reason: key,
          );
        }
        // Three quarters of its size, or all there is above Talk and Dismiss.
        expect(
          box.height,
          greaterThanOrEqualTo(
            math.min(0.75 * natural, shownBottom - 8 - video.top) - 0.5,
          ),
        );
        for (final badge in [find.byType(CsLiveBadge)]) {
          if (badge.evaluate().isEmpty) continue;
          final room =
              (ring
                  ? math.min(
                      video.bottom,
                      tester
                              .getRect(find.byKey(const Key('live.ringBar')))
                              .top -
                          8,
                    )
                  : video.bottom - 60) -
              tester.getRect(badge).bottom;
          if (room < 0.75 * natural) continue;
          expect(box.top, greaterThanOrEqualTo(tester.getRect(badge).bottom));
        }
        if (ring) {
          final bar = tester.getRect(find.byKey(const Key('live.ringBar')));
          expect(box.bottom, lessThanOrEqualTo(bar.top + 0.5));
          // Right above it when it covers the video's own buttons.
          if (bar.top < video.bottom - 52) {
            expect(box.bottom, closeTo(bar.top - 8, 1));
          }
        }
        await close(tester);
      });
    }

    testWidgets('with no picture yet it stays in the middle', (tester) async {
      hub = _NoPicture();
      await tester.pumpWidget(door());
      await frames(tester, 2);
      expect(pill, findsNothing);
      final video = tester.getRect(stage);
      expect(tester.getCenter(spinner).dx, closeTo(video.center.dx, 1));
      await close(tester);
    });

    testWidgets('it has the scrim of the buttons beside it', (tester) async {
      await tester.pumpWidget(door(withPicture: true));
      await frames(tester);
      final decoration =
          tester.widget<DecoratedBox>(pill).decoration as BoxDecoration;
      expect(decoration.color!.a, closeTo(0.55, 0.01));
      await close(tester);
    });
  });

  group('a frozen video being opened again', () {
    final pill = find.byKey(const Key('live.waitingPill'));

    testWidgets('shows the pill over the last frame, and the title does not '
        'say it too', (tester) async {
      late _Freezable cubit;
      await tester.pumpWidget(
        themedApp(
          BlocProvider(
            create: (_) {
              cubit = _Freezable(
                hub: hub,
                engine: engine,
                sharer: RecordingSharer(),
                clock: testClock,
                cameraId: DemoHub.doorId,
                camera: DemoHub.cameras(testNow)
                    .firstWhere((c) => c.id == DemoHub.doorId),
              );
              return startedLive(cubit);
            },
            child: CameraView(hub: hub),
          ),
        ),
      );
      await frames(tester);
      engine.opened.single.play();
      await frames(tester);
      expect(pill, findsNothing);
      cubit.freeze();
      await frames(tester);
      expect(pill, findsOneWidget);
      expect(find.text('Reconnecting…'), findsOneWidget);
      expect(
        find.descendant(of: pill, matching: find.text('Reconnecting…')),
        findsOneWidget,
      );
      cubit.thaw();
      await frames(tester);
      expect(pill, findsNothing);
      expect(find.text('Reconnecting…'), findsNothing);
      // Never over a panel that says why there is no video.
      cubit.freeze();
      hub.push(
        CameraUpdated(
          DemoHub.cameras(testNow)
              .firstWhere((c) => c.id == DemoHub.doorId)
              .copyWith(status: CameraStatus.privacy),
        ),
      );
      await frames(tester);
      expect(find.byKey(const Key('live.privacyPanel')), findsOneWidget);
      expect(pill, findsNothing);
      await close(tester);
    });
  });

  group('a ring tapped while it connects', () {
    // Talk and Dismiss cover the bottom of the screen: the spinner and its
    // words stay above them, in the page and in full screen, at any text.
    for (final (name, size, scale, full) in [
      ('page', const Size(390, 844), 1.0, false),
      ('page at 2x text', const Size(390, 844), 2.0, false),
      ('full screen, a phone on its side', const Size(844, 390), 1.0, true),
      ('full screen at 2x text', const Size(844, 390), 2.0, true),
      ('full screen, upright', const Size(390, 844), 1.0, true),
    ]) {
      testWidgets(name, (tester) async {
        tester.view
          ..physicalSize = const Size(390, 844)
          ..devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        addTearDown(tester.platformDispatcher.clearAllTestValues);
        await tester.pumpWidget(door(ring: true));
        await frames(tester);
        if (full) {
          await tester.tap(
            find.byKey(const Key('live.fullscreen')).hitTestable(),
          );
          await frames(tester);
        }
        // Then turned and scaled, as a person's phone may be.
        tester.view.physicalSize = size;
        tester.platformDispatcher.textScaleFactorTestValue = scale;
        await frames(tester);
        final bar = tester.getRect(find.byKey(const Key('live.ringBar')));
        final group = tester
            .getRect(spinner)
            .expandToInclude(tester.getRect(words));
        expect(spinner, findsOneWidget);
        expect(
          group.bottom,
          lessThanOrEqualTo(bar.top + 0.5),
          reason: 'the bar is at ${bar.top}, the words end at ${group.bottom}',
        );
        await close(tester);
      });
    }
  });
}

LiveCubit startedLive(LiveCubit c) {
  unawaited(c.start());
  return c;
}

/// A page whose video the test freezes and thaws (a stall, as the cubit
/// finds one).
class _Freezable extends LiveCubit {
  _Freezable({
    required super.hub,
    required super.engine,
    required super.sharer,
    required super.clock,
    required super.cameraId,
    super.camera,
    super.placeholder,
  });

  void freeze() => emit(state.copyWith(stalled: true));
  void thaw() => emit(state.copyWith(stalled: false));
}

/// A hub whose camera pictures never come.
class _NoPicture extends FakeHubRepository {
  _NoPicture() : super(clock: testClock, bundle: DiskBundle());

  @override
  Future<Result<Uint8List>> snapshot(
    String cameraId, {
    String stream = 'sub',
  }) => Completer<Result<Uint8List>>().future;
}
