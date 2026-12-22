import 'dart:async';
import 'dart:ui' as ui;

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/design/side_strip/side_strip_symbols.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/alerts/presentation/screens/alerts_screen.dart';
import 'package:camstead/features/alerts/presentation/screens/camera_alerts_screen.dart';
import 'package:camstead/features/detection/detection_paths.dart';
import 'package:camstead/features/history/presentation/screens/clip_player_screen.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

import '../helpers/app_fonts.dart';
import '../helpers/duo.dart';
import '../helpers/fake_video.dart';
import '../helpers/test_app.dart';
import '../helpers/themed.dart';

/// The whole app (demo mode) as an iPhone Duo is held, and an ordinary
/// iPhone on its side (ADR 0122): one sheet a screen, its theme and text size
/// changing from posture to posture. What iOS draws beside the camera is a
/// sketch: where its buttons go, not how they look.
const _held = <(Duo, String, double)>[
  (Duo.closed, 'lagoon', 1),
  (Duo.closed, 'lagoon_night', 2),
  (Duo.open, 'lagoon_night', 1),
  (Duo.closedOnSide, 'sunrise', 1),
  (Duo.openOnSide, 'lagoon', 1),
  (Duo.phoneOnSide, 'lagoon_night', 1),
];

void main() {
  tearDown(() async {
    SideStrip.instance.debugReset();
    await resetTestApp();
  });

  Future<void> start(WidgetTester tester, Duo duo) async {
    FakeVideoPlatform.install(
      frame: () => Image.asset('assets/demo/door_person.png', fit: BoxFit.fill),
    );
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SideStrip.debugChannel,
      (_) async => null,
    );
    // What the alerts pages ask the phone: its time zone, and whether it
    // shows alerts.
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      const MethodChannel('flutter_timezone'),
      (_) async => null,
    );
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await tester.runAsync(loadAppFonts);
    await pumpTestApp(tester);
    GetIt.I
      ..unregister<AlertPermission>()
      ..registerSingleton<AlertPermission>(
        FakeAlertPermission(access: AlertAccess.on),
      );
    holdDuo(tester, duo);
    await settle(tester, const Duration(milliseconds: 300));
    final demo = find.byKey(const Key('welcome.demo'));
    await tester.ensureVisible(demo);
    await tester.tap(demo);
    await settle(tester);
  }

  Future<ui.Image> picture(WidgetTester tester, Duo duo) async {
    await _decodeImages(tester);
    await settle(tester);
    expect(tester.takeException(), isNull, reason: '$duo');
    return (await tester.runAsync(() => _picture(tester, duo)))!;
  }

  void sheet(String name, Future<void> Function(WidgetTester tester) open) {
    if (skipOffLinux('duo $name')) return;
    testWidgets('duo $name', (tester) async {
      await start(tester, _held.first.$1);
      await open(tester);
      final pictures = <ui.Image>[];
      for (final (duo, theme, scale) in _held) {
        await GetIt.I<ThemeCubit>().selectTheme(theme);
        tester.platformDispatcher.textScaleFactorTestValue = scale;
        holdDuo(tester, duo);
        await settle(tester);
        pictures.add(await picture(tester, duo));
      }
      final all = await tester.runAsync(() => _tile(pictures));
      await expectLater(all, matchesGoldenFile('goldens/linux/duo_$name.png'));
      await closeTestApp(tester);
    });
  }

  // A case over the left edge, darkened here, with "Shift Left Edge" on.
  if (!skipOffLinux('duo case')) {
    testWidgets('duo case', (tester) async {
      const duo = Duo.closedInCase;
      await start(tester, duo);
      final pictures = [await picture(tester, duo)];
      Future<void> next(
        String theme,
        Future<void> Function() go, {
        double text = 1,
      }) async {
        await go();
        await GetIt.I<ThemeCubit>().selectTheme(theme);
        tester.platformDispatcher.textScaleFactorTestValue = text;
        await settle(tester);
        pictures.add(await picture(tester, duo));
      }

      await next('lagoon_night', () => _live(tester));
      tapStrip('Back');
      await settle(tester);
      await next('sunrise', () => tapTab('History'));
      await next('lagoon', () => _clip(tester));
      tapStrip('Back');
      await settle(tester);
      await next('lagoon_night', () => tapTab('Settings'), text: 2);
      tester.platformDispatcher.textScaleFactorTestValue = 1;
      holdDuo(tester, Duo.closedInCaseOnSide);
      await GetIt.I<ThemeCubit>().selectTheme('sunrise');
      await settle(tester);
      pictures.add(await picture(tester, Duo.closedInCaseOnSide));
      final all = await tester.runAsync(() => _tile(pictures));
      await expectLater(all, matchesGoldenFile('goldens/linux/duo_case.png'));
      await closeTestApp(tester);
    });
  }

  sheet('cameras', (_) async {});
  sheet('live', _live);
  sheet('live_full', (tester) async {
    await _live(tester);
    await tester.tap(find.byKey(const Key('live.fullscreen')).hitTestable());
    await settle(tester);
  });
  sheet('history', (tester) => tapTab('History').then((_) => settle(tester)));
  sheet('clip', _clip);
  sheet('clip_full', (tester) async {
    await _clip(tester);
    await tester.tap(find.byKey(const Key('clip.fullscreen')).hitTestable());
    await settle(tester, const Duration(seconds: 1));
    // Paused: its controls stay.
    await tester.tap(find.byKey(const Key('clip.play')).hitTestable().last);
    await settle(tester);
  });
  sheet('settings', (tester) => tapTab('Settings').then((_) => settle(tester)));
  sheet('appearance', (tester) async {
    await tapTab('Settings');
    await settle(tester);
    await tester.tap(find.text('Appearance').hitTestable().first);
    await settle(tester);
  });
  sheet('alerts', _alerts);
  sheet('alerts_camera', (tester) async {
    // From live view's bell, in the strip.
    await _live(tester);
    tapStrip('Alerts');
    await settle(tester);
    expect(find.byType(CameraAlertsView), findsOneWidget);
  });
  // Tune this camera (ADR 0123): the area, with the picture.
  sheet('tune', (tester) async {
    await _live(tester);
    unawaited(
      GoRouter.of(tester.element(find.byType(CameraView)))
          .push(DetectionPaths.tune(DemoHub.livingId)),
    );
    await settle(tester);
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 100)),
    );
    await settle(tester);
    final skip = find.byKey(const Key('tune.skip'));
    await tester.ensureVisible(skip);
    await settle(tester);
    await tester.tap(skip);
    await settle(tester);
    expect(find.byKey(const Key('tune.area')), findsOneWidget);
  });
  sheet('event', (tester) async {
    await tapTab('History');
    await settle(tester);
    final event = find.byWidgetPredicate(
      (w) => w.key.toString().contains("'event."),
    );
    await tester.ensureVisible(event.first);
    await settle(tester);
    await tester.tap(event.first);
    await settle(tester);
  });
}

Future<void> _alerts(WidgetTester tester) async {
  await tapTab('Settings');
  await settle(tester);
  await tester.tap(find.text('Alerts').hitTestable().first);
  await settle(tester);
  expect(find.byType(AlertsView), findsOneWidget);
}

Future<void> _live(WidgetTester tester) async {
  final door = find.text('Front Door').hitTestable();
  await tester.tap(door.first);
  await settle(tester);
  expect(find.byType(CameraView), findsOneWidget);
}

Future<void> _clip(WidgetTester tester) async {
  await tapTab('History');
  await settle(tester);
  await tester.tap(
    find
        .byWidgetPredicate((w) => w.key.toString().contains("'clip."))
        .hitTestable()
        .first,
  );
  await settle(tester);
  expect(find.byType(ClipPlayerView), findsOneWidget);
}

Future<void> _decodeImages(WidgetTester tester) =>
    tester.runAsync<void>(() async {
      for (final element in find.byType(Image).evaluate().toList()) {
        if (!element.mounted) continue;
        await precacheImage((element.widget as Image).image, element);
      }
    });

Future<ui.Image> _picture(WidgetTester tester, Duo duo) async {
  final app = await captureImage(tester.allElements.first);
  final recorder = ui.PictureRecorder();
  // One pixel a point: small files, and the sketch's numbers are points.
  final canvas = Canvas(recorder)
    ..drawImageRect(
      app,
      Offset.zero & Size(app.width.toDouble(), app.height.toDouble()),
      Offset.zero & duo.size,
      Paint()..filterQuality = FilterQuality.medium,
    );
  if (duo.strip && SideStrip.instance.debugShown?['hidden'] == null) {
    _sketch(canvas, duo);
  }
  if (duo.name.startsWith('closedInCase')) {
    final upright = duo.size.height > duo.size.width;
    canvas.drawRect(
      Offset.zero &
          (upright
              ? Size(Duo.caseEdge, duo.size.height)
              : Size(duo.size.width, Duo.caseEdge)),
      Paint()..color = Colors.black87,
    );
  }
  return await recorder.endRecording().toImage(
    duo.size.width.round(),
    duo.size.height.round(),
  );
}

/// iOS's strip, at the places measured on the simulator: the clock and the
/// signal upright, the page's buttons, the tabs at the foot.
void _sketch(Canvas canvas, Duo duo) {
  final shown = SideStrip.instance.debugShown ?? const {};
  final dark = shown['dark'] == true;
  final ink = (dark ? Colors.white : Colors.black).withValues(
    alpha: shown['blocked'] == true ? 0.3 : 0.9,
  );
  final x = duo.edge == SideStripEdge.left ? 36.0 : duo.size.width - 48;
  final line = Paint()
    ..color = ink
    ..style = PaintingStyle.stroke;
  void icon(Object? item, double y) {
    final data = sideStripSymbols.entries
        .where((e) => e.value == (item! as Map)['symbol'])
        .firstOrNull
        ?.key;
    if (data == null) return;
    final painter = TextPainter(
      textDirection: TextDirection.ltr,
      text: TextSpan(
        text: String.fromCharCode(data.codePoint),
        style: TextStyle(
          fontFamily: data.fontFamily,
          package: data.fontPackage,
          fontSize: 22,
          color: ink,
        ),
      ),
    )..layout();
    painter.paint(canvas, Offset(x - painter.width / 2, y - 11));
  }

  final upright = duo.size.height > duo.size.width;
  if (upright) canvas.drawCircle(Offset(x, 130), 20, line);
  var y = upright ? 198.0 : 48.0;
  for (final item in [?shown['leading'], ...?shown['actions'] as List?]) {
    canvas.drawCircle(Offset(x, y), 24, line);
    icon(item, y);
    y += 56;
  }
  final tabs = ((shown['tabs'] as Map?)?['items'] as List?) ?? const [];
  final top = duo.size.height - 80 - 50.0 * (tabs.length - 1);
  for (final (index, tab) in tabs.indexed) {
    icon(tab, top + 50 * index);
  }
}

Future<ui.Image> _tile(List<ui.Image> pictures) async {
  const gap = 12.0;
  // The upright ones, then those on their side.
  final rows = [pictures.sublist(0, 3), pictures.sublist(3)];
  final recorder = ui.PictureRecorder();
  final canvas = Canvas(recorder)
    ..drawColor(const Color(0xFF7A8A94), BlendMode.src);
  var y = gap;
  var width = 0.0;
  for (final row in rows) {
    var x = gap;
    for (final picture in row) {
      canvas.drawImage(picture, Offset(x, y), Paint());
      x += picture.width + gap;
    }
    if (x > width) width = x;
    y += row.map((p) => p.height).reduce((a, b) => a > b ? a : b) + gap;
  }
  return await recorder.endRecording().toImage(width.round(), y.round());
}
