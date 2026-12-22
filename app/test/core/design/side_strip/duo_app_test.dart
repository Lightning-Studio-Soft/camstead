import 'dart:async';
import 'dart:math' as math;

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/history/presentation/widgets/clip_controls.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

import '../../../helpers/app_fonts.dart';
import '../../../helpers/duo.dart';
import '../../../helpers/fake_video.dart';
import '../../../helpers/test_app.dart';
import '../../../helpers/themed.dart';

/// The whole app (demo mode) held as an iPhone Duo is.
void main() {
  final calls = <MethodCall>[];

  setUp(() {
    calls.clear();
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          ..setMockMethodCallHandler(SideStrip.debugChannel, (c) async {
            calls.add(c);
            return null;
          });
    addTearDown(
      () => messenger.setMockMethodCallHandler(SideStrip.debugChannel, null),
    );
  });
  tearDown(() async {
    SideStrip.instance.debugReset();
    await resetTestApp();
  });

  Future<void> start(WidgetTester tester, Duo duo, {String? at}) async {
    await pumpTestApp(tester, initialLocation: at);
    holdDuo(tester, duo);
    await settle(tester, const Duration(milliseconds: 300));
    final demo = find.byKey(const Key('welcome.demo'));
    await tester.ensureVisible(demo);
    await tester.tap(demo);
    await settle(tester);
  }

  /// Nothing of ours that can be read or pressed is beside the app's room.
  void expectClear(WidgetTester tester, Duo duo) {
    for (final type in [Text, Icon, IconButton, CsCircleButton]) {
      for (final element in find.byType(type).hitTestable().evaluate()) {
        final box = element.renderObject! as RenderBox;
        final rect = box.localToGlobal(Offset.zero) & box.size;
        expect(
          // A row that scrolls sideways ends at the strip.
          duo.app.contains(rect.center),
          isTrue,
          reason: '${element.widget} at $rect, outside ${duo.app}',
        );
      }
    }
  }

  /// The same to the pixel, on both sides: what is under a case or beside a
  /// camera can't be read, even in part. Returns the least space between
  /// them and the safe area at the left.
  double expectRoom(WidgetTester tester, Duo duo, String where) {
    final room = duo.padding.deflateRect(Offset.zero & duo.size);
    var left = double.infinity;
    for (final type in [Text, IconButton, CsCircleButton, CsButton]) {
      for (final element in find.byType(type).hitTestable().evaluate()) {
        // A row that scrolls sideways runs to the edge of the screen.
        if (element.findAncestorWidgetOfExactType<CsEdgeRow>() != null ||
            element.findAncestorWidgetOfExactType<CsFadeEnd>() != null) {
          continue;
        }
        final box = element.renderObject! as RenderBox;
        final rect = box.localToGlobal(Offset.zero) & box.size;
        expect(
          rect.left >= room.left - 0.1 && rect.right <= room.right + 0.1,
          isTrue,
          reason: '$where: ${element.widget} at $rect, outside $room',
        );
        left = math.min(left, rect.left);
      }
    }
    return left - room.left;
  }

  testWidgets('closed: the tabs and the page buttons are in the strip', (
    tester,
  ) async {
    await start(tester, Duo.closed);
    expect(find.byType(NavigationBar), findsNothing);
    expect(find.byKey(const Key('tabs.rail')), findsNothing);
    expect(strip.tabs, ['Cameras', 'History', 'Settings']);
    expect(strip.leading, isNull);
    expect(strip.actions, contains('Add camera'));
    expect(find.byKey(const Key('cameras.add')).hitTestable(), findsNothing);
    expectClear(tester, Duo.closed);

    await tapTab('History');
    await settle(tester);
    expect(find.byKey(const Key('history.mode')).hitTestable(), findsOneWidget);
    expect(strip.actions, isEmpty);
    expectClear(tester, Duo.closed);
    await closeTestApp(tester);
  });

  for (final duo in [
    Duo.closed,
    Duo.closedOnSide,
    Duo.closedOnOtherSide,
    Duo.halfLeft,
  ]) {
    testWidgets(
      '${duo.name}: live view has Back, its alerts and its settings there',
      (tester) async {
        await start(tester, duo);
        final tile = find.byWidgetPredicate(
          (w) =>
              w.key is ValueKey<String> &&
              (w.key! as ValueKey<String>).value.startsWith('camera.'),
        );
        await tester.ensureVisible(tile.first);
        await settle(tester);
        await tester.tap(tile.first);
        await settle(tester);
        expect(find.byType(CameraView), findsOneWidget);
        expect(strip.leading, 'Back');
        expect(strip.actions, ['Alerts', 'Camera settings']);
        expect(strip.tabs, isEmpty);
        expect(find.byKey(const Key('live.back')).hitTestable(), findsNothing);
        expectClear(tester, duo);
        tapStrip('Back');
        await settle(tester);
        expect(find.byType(CameraView), findsNothing);
        expect(strip.tabs, hasLength(3));
        await closeTestApp(tester);
      },
    );
  }

  testWidgets('a live camera goes on while the phone is opened, turned and '
      'closed, and Close is in the strip', (tester) async {
    await start(tester, Duo.openOnSide);
    expect(find.byType(CameraView), findsOneWidget, reason: 'beside the list');
    LiveCubit cubit() =>
        tester.element(find.byType(CameraView)).read<LiveCubit>();
    final before = cubit();
    final state = tester.state(find.byType(CameraView));
    expect(strip.leading, 'Close');
    expect(strip.actions, ['Alerts', 'Camera settings']);
    // The list's own buttons stay over the list.
    expect(find.byKey(const Key('cameras.add')).hitTestable(), findsOneWidget);
    expectClear(tester, Duo.openOnSide);
    for (final duo in [
      Duo.open,
      Duo.openOnSide,
      Duo.closed,
      Duo.closedOnSide,
      Duo.halfLeft,
      Duo.openOnSide,
    ]) {
      holdDuo(tester, duo);
      await settle(tester, const Duration(milliseconds: 600));
      expect(tester.takeException(), isNull, reason: duo.name);
      expect(tester.state(find.byType(CameraView)), state, reason: duo.name);
      expect(cubit(), before, reason: duo.name);
      if (duo.strip) expectClear(tester, duo);
    }
    tapStrip('Close');
    await settle(tester);
    expect(find.byType(CameraView), findsNothing);
    await closeTestApp(tester);
  });

  testWidgets('open and upright the bars are ours', (tester) async {
    await start(tester, Duo.open);
    expect(find.byKey(const Key('tabs.rail')), findsOneWidget);
    expect(find.byKey(const Key('cameras.add')).hitTestable(), findsOneWidget);
    await closeTestApp(tester);
  });

  testWidgets('a sheet turns the strip off and stays clear of it', (
    tester,
  ) async {
    await start(tester, Duo.closed);
    final context = tester.element(
      find.byType(CsCircleButton, skipOffstage: false).first,
    );
    showCsConfirm(
      context,
      title: 'Sure?',
      helper: 'Really',
      confirmLabel: 'Yes',
      cancelLabel: 'No',
    ).ignore();
    await settle(tester);
    expect(strip.blocked, isTrue);
    expectClear(tester, Duo.closed);
    final add = strip.actions;
    expect(add, contains('Add camera'));
    tapStrip('Add camera');
    await settle(tester);
    expect(find.text('Sure?'), findsOneWidget, reason: 'the page did nothing');
    await tester.tap(find.text('No'));
    await settle(tester);
    expect(strip.blocked, isFalse);
    await closeTestApp(tester);
  });

  testWidgets('full screen has the whole display and no orientation lock on '
      'the open one', (tester) async {
    final platform = _platformCalls(tester);
    await start(tester, Duo.openOnSide);
    final full = find.byKey(const Key('live.fullscreen'));
    await tester.tap(full.hitTestable());
    await settle(tester);
    expect(SideStrip.instance.debugShown, {'hidden': true});
    final locks = platform.where(
      (c) => c.method == 'SystemChrome.setPreferredOrientations',
    );
    expect(locks, isEmpty);
    expect(
      tester.getSize(find.byType(AspectRatio).last).width,
      Duo.openOnSide.size.width,
    );
    expectClear(tester, Duo.openOnSide);
    await tester.tap(full.hitTestable().last);
    await settle(tester);
    expect(strip.leading, 'Close');
    await closeTestApp(tester);
  });

  testWidgets('a phone opened on Cameras shows one beside the list', (
    tester,
  ) async {
    await start(tester, Duo.closed);
    expect(find.byType(CameraView), findsNothing);
    holdDuo(tester, Duo.openOnSide);
    await settle(tester);
    expect(find.byType(CameraView), findsOneWidget);
    tapStrip('Close');
    await settle(tester);
    // Closed by the user: it doesn't come back by itself.
    for (final duo in [Duo.closed, Duo.openOnSide]) {
      holdDuo(tester, duo);
      await settle(tester);
    }
    expect(find.byType(CameraView), findsNothing);
    await closeTestApp(tester);
  });

  Future<void> openClip(WidgetTester tester) async {
    await tapTab('History');
    await settle(tester);
    await tester.tap(
      find
          .byWidgetPredicate((w) => w.key.toString().contains("'clip."))
          .hitTestable()
          .first,
    );
    await settle(tester);
  }

  testWidgets('a clip on the full screen: its controls come and go, and the '
      'phone turns only until it is opened', (tester) async {
    FakeVideoPlatform.install();
    final platform = _platformCalls(tester);
    List<Object?> turns() => [
      for (final c in platform)
        if (c.method == 'SystemChrome.setPreferredOrientations')
          (c.arguments as List).length,
    ];
    await start(tester, Duo.closed);
    await openClip(tester);
    await tester.tap(find.byKey(const Key('clip.fullscreen')).hitTestable());
    await settle(tester, const Duration(seconds: 1));
    expect(find.byKey(const Key('clip.full')), findsOneWidget);
    expect(SideStrip.instance.debugShown, {'hidden': true});
    expect(turns(), [2], reason: 'both ways of landscape');
    expectClear(tester, Duo.closed);

    final exit = find.byKey(const Key('clip.exitFullscreen')).hitTestable();
    expect(exit, findsOneWidget);
    await settle(tester, const Duration(seconds: 3));
    expect(exit, findsNothing, reason: 'they go while it plays');
    await tester.tapAt(const Offset(200, 300));
    await settle(tester, const Duration(milliseconds: 600));
    expect(exit, findsOneWidget);
    await tester.tap(find.byKey(const Key('clip.play')).hitTestable());
    await settle(tester, const Duration(seconds: 5));
    expect(exit, findsOneWidget, reason: 'paused: they stay');

    holdDuo(tester, Duo.openOnSide);
    await settle(tester, const Duration(milliseconds: 600));
    expect(turns(), [2, 0], reason: 'opened: it is let go');
    expect(find.byKey(const Key('clip.full')), findsOneWidget);
    expectClear(tester, Duo.openOnSide);

    await tester.tap(exit);
    await settle(tester);
    expect(find.byKey(const Key('clip.full')), findsNothing);
    expect(turns(), [2, 0], reason: 'nothing left to let go');
    expect(strip.leading, 'Back');
    await closeTestApp(tester);
  });

  testWidgets(
    'a long sheet on a phone on its side leaves room to tap it away',
    (tester) async {
      FakeVideoPlatform.install();
      await start(tester, Duo.closed);
      await openClip(tester);
      holdDuo(tester, Duo.closedOnSide);
      await settle(tester);
      final trim = find.byKey(const Key('clip.trim'));
      await tester.dragFrom(const Offset(250, 300), const Offset(0, -260));
      await settle(tester);
      await tester.tap(trim.hitTestable().first);
      await settle(tester);
      final sheet = find.byType(BottomSheet);
      expect(sheet, findsOneWidget);
      final top = tester.getTopLeft(sheet).dy;
      expect(top, greaterThanOrEqualTo(kMinInteractiveDimension));
      await tester.tapAt(Offset(300, top / 2));
      await settle(tester);
      expect(sheet, findsNothing);
      await closeTestApp(tester);
    },
  );

  testWidgets('a clip fills its frame, however few its pixels', (tester) async {
    FakeVideoPlatform.install(
      frame: () => const ColoredBox(key: Key('frame'), color: Colors.red),
    );
    await start(tester, Duo.closed);
    await openClip(tester);
    holdDuo(tester, Duo.openOnSide);
    await settle(tester);
    expect(
      tester.getSize(find.byType(ClipStage)).width,
      greaterThan(640),
      reason: "the fake's own width",
    );
    expect(
      tester.getRect(find.byKey(const Key('frame'))).width,
      moreOrLessEquals(tester.getSize(find.byType(ClipStage)).width),
    );
    await closeTestApp(tester);
  });

  testWidgets('a toast stays clear of the strip', (tester) async {
    await start(tester, Duo.closedOnSide);
    CsToastController.global.show(
      CsToastMessage('A long line that takes all the room it can get'),
    );
    await settle(tester, const Duration(milliseconds: 600));
    final toast = find.textContaining('A long line');
    expect(toast, findsOneWidget);
    expect(
      tester.getRect(toast).right,
      lessThan(Duo.closedOnSide.app.right - CsSpace.s12),
    );
    await closeTestApp(tester);
  });

  // iOS's "Shift Left Edge" makes the screen narrower and says nothing else.
  testWidgets('a case over the left edge: no page is under it', (tester) async {
    // What stands nearer the edge than a page's margin moves in; the rest
    // stays where it is without a case.
    Future<void> clear(String where) async {
      holdDuo(tester, Duo.closed);
      await settle(tester, const Duration(milliseconds: 600));
      final before = expectRoom(tester, Duo.closed, where);
      holdDuo(tester, Duo.closedShifted);
      await settle(tester, const Duration(milliseconds: 600));
      expect(tester.takeException(), isNull, reason: where);
      expect(
        expectRoom(tester, Duo.closedShifted, where),
        moreOrLessEquals(math.max(before, CsSpace.screen), epsilon: 0.5),
        reason: where,
      );
    }

    Future<void> tap(Finder finder) async {
      await tester.ensureVisible(finder.first);
      await settle(tester, const Duration(milliseconds: 300));
      await tester.tap(finder.hitTestable().first);
      await settle(tester);
    }

    Finder keyed(String start) =>
        find.byWidgetPredicate((w) => w.key.toString().contains("'$start"));

    FakeVideoPlatform.install();
    // The test font is wider than any of ours.
    await tester.runAsync(loadAppFonts);
    await pumpTestApp(tester);
    holdDuo(tester, Duo.closedShifted);
    await settle(tester, const Duration(milliseconds: 300));
    await clear('Welcome');
    await tap(find.byKey(const Key('welcome.demo')));
    expect(strip.tabs, ['Cameras', 'History', 'Settings']);
    expect(find.byKey(const Key('tabs.rail')), findsNothing);
    await clear('Cameras');

    CsToastController.global.show(
      CsToastMessage('A long line that takes all the room it can get'),
    );
    await settle(tester, const Duration(milliseconds: 600));
    expect(find.textContaining('A long line'), findsOneWidget);
    await clear('A toast');
    await settle(tester, const Duration(seconds: 6));

    await tap(keyed('camera.'));
    expect(find.byType(CameraView), findsOneWidget);
    expect(strip.leading, 'Back');
    await clear('Live view');
    await tap(find.byKey(const Key('live.fullscreen')));
    expect(SideStrip.instance.debugShown, {'hidden': true});
    await clear('Live view, full screen');
    await tester.tap(
      find.byKey(const Key('live.fullscreen')).hitTestable().last,
    );
    await settle(tester);
    tapStrip('Back');
    await settle(tester);

    await tapTab('History');
    await settle(tester);
    await clear('History');
    await tap(keyed('clip.'));
    await clear('A clip');
    await tap(find.byKey(const Key('clip.fullscreen')));
    await tester.tap(find.byKey(const Key('clip.play')).hitTestable().last);
    await settle(tester);
    await clear('A clip, full screen');
    await tester.tap(
      find.byKey(const Key('clip.exitFullscreen')).hitTestable(),
    );
    await settle(tester);
    await tap(find.byKey(const Key('clip.trim')));
    expect(find.byType(BottomSheet), findsOneWidget);
    await clear('A sheet');
    await tester.tapAt(Offset(Duo.closed.size.width / 2, 20));
    await settle(tester);
    tapStrip('Back');
    await settle(tester);
    await tap(keyed('event.'));
    await clear('An event');
    tapStrip('Back');
    await settle(tester);

    await tapTab('Settings');
    await settle(tester);
    await clear('Settings');
    for (final page in ['Appearance', 'App lock', 'Hub', 'Alerts']) {
      await tap(find.text(page));
      await clear(page);
      tapStrip('Back');
      await settle(tester);
    }
    await closeTestApp(tester);
  });

  testWidgets('a case over the left edge: frames and banners clear it too', (
    tester,
  ) async {
    FakeVideoPlatform.install();
    await tester.runAsync(loadAppFonts);
    await start(tester, Duo.closed);
    final router = GoRouter.of(tester.element(find.text('Front Door').first));

    double left(Finder finder) => tester.getRect(finder).left;
    Future<void> moves(Finder finder, double from, double to) async {
      for (final (duo, margin) in [
        (Duo.closed, from),
        (Duo.closedShifted, to),
        (Duo.closed, from),
      ]) {
        holdDuo(tester, duo);
        await settle(tester, const Duration(milliseconds: 600));
        expect(tester.takeException(), isNull, reason: '$finder, $duo');
        expect(
          left(finder),
          moreOrLessEquals(margin, epsilon: 0.5),
          reason: '$finder, $duo',
        );
      }
    }

    unawaited(router.push<void>(AppRoutes.liveGrid));
    await settle(tester);
    await moves(find.text('Live grid').hitTestable(), 16, CsSpace.screen);
    router.pop();
    await settle(tester);

    unawaited(router.push<void>(AppRoutes.camera(DemoHub.livingId)));
    await settle(tester);
    await moves(find.byKey(const Key('live.name')), 16, CsSpace.screen);
    // The frame around the video.
    await moves(
      find
          .ancestor(
            of: find.byKey(const Key('live.video')),
            matching: find.byType(AspectRatio),
          )
          .last,
      CsSpace.s12,
      CsSpace.screen,
    );
    router.pop();
    await settle(tester);

    (GetIt.I<HubSessions>().active! as FakeHubRepository).ring();
    await settle(tester);
    await moves(
      find.byKey(const Key('ring.sheet')),
      CsSpace.s12,
      CsSpace.screen,
    );
    await tester.tap(find.byKey(const Key('ring.dismiss')));
    await settle(tester);
    await closeTestApp(tester);
  });

  testWidgets('only the closed phone, upright, is taken for one in a case', (
    tester,
  ) async {
    late double margin;
    await tester.pumpWidget(
      themedApp(
        SideStripFrame(
          child: Builder(
            builder: (context) {
              margin = SideStripScope.leftMargin(context, CsSpace.s12);
              return const SizedBox.expand();
            },
          ),
        ),
      ),
    );
    for (final duo in Duo.values) {
      holdDuo(tester, duo);
      await tester.pump();
      expect(
        margin,
        duo == Duo.closedShifted ? CsSpace.screen : CsSpace.s12,
        reason: '$duo',
      );
    }
  });

  testWidgets('any other iPhone on its side: nothing beside its camera', (
    tester,
  ) async {
    const duo = Duo.phoneOnSide;
    void clear(String where) => expectRoom(tester, duo, where);

    FakeVideoPlatform.install();
    // The test font is wider than any of ours.
    await tester.runAsync(loadAppFonts);
    await start(tester, duo);
    expect(find.byKey(const Key('tabs.rail')), findsOneWidget);
    clear('Cameras');
    await tester.tap(find.text('History').hitTestable());
    await settle(tester);
    clear('History');
    final event = find.byWidgetPredicate(
      (w) => w.key.toString().contains("'event."),
    );
    await tester.tap(event.hitTestable().first);
    await settle(tester);
    clear('Event');
    expect(
      find.byKey(const Key('event.watch')).hitTestable(),
      findsOneWidget,
      reason: 'beside the picture, without scrolling',
    );
    await tester.tap(find.byType(BackButtonIcon).hitTestable().first);
    await settle(tester);
    await tester.tap(find.text('Settings').hitTestable());
    await settle(tester);
    clear('Settings');
    for (final page in ['Appearance', 'App lock', 'Hub', 'Alerts']) {
      final row = find.text(page);
      await tester.ensureVisible(row.first);
      await settle(tester, const Duration(milliseconds: 300));
      await tester.tap(row.hitTestable().first);
      await settle(tester);
      clear(page);
      await tester.tap(find.byType(BackButtonIcon).hitTestable().first);
      await settle(tester);
    }
    await closeTestApp(tester);
  });
}

/// What the app asks of the system, kept from here on.
List<MethodCall> _platformCalls(WidgetTester tester) {
  final calls = <MethodCall>[];
  final messenger = tester.binding.defaultBinaryMessenger
    ..setMockMethodCallHandler(SystemChannels.platform, (c) async {
      calls.add(c);
      return null;
    });
  addTearDown(
    () => messenger.setMockMethodCallHandler(SystemChannels.platform, null),
  );
  return calls;
}
