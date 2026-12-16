import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_tile.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';

import 'support.dart';

/// Journeys in Phone only (the hub inside the app, ADR 0018) against a real
/// Reolink camera: `--dart-define=CAM_HOST=…` (required: the camera's address),
/// `CAM_USER` (default admin) and `CAM_PASS` (empty: a reset camera's
/// factory login, admin with no password). Agents use the camera's second
/// admin-level user, not admin (root AGENTS.md, "Owner's camera"). Pass the
/// login with `--dart-define-from-file`, never on a logged command line.
/// The screens show a real home: run them into a `private/`
/// folder (rule 11). Each journey puts back what it changes on the camera;
/// the QA script reads the camera before and after (docs/qa/2026-10-17-ios-sim).
const camHost = String.fromEnvironment('CAM_HOST');
const camPassword = String.fromEnvironment('CAM_PASS');

/// The app's English strings (the journeys run in English).
final AppLocalizations l10n = lookupAppLocalizations(const Locale('en'));

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

/// The active hub: the one inside the app.
HubRepository get hub => GetIt.I<HubSessions>().require;

/// A fresh Phone only with the camera added through Add camera, as a new
/// owner would; back on the cameras. Returns the camera's id.
Future<String> phoneOnlyWithCamera(WidgetTester tester) async {
  await launchApp(tester);
  // A clean start: forget what an earlier run set up. Relaunching
  // registers new instances: read them after.
  if (GetIt.I<PhoneHub>().hubId != null || GetIt.I<HubSessions>().hasHub) {
    await GetIt.I<HubSessions>().forgetAll();
    await GetIt.I<PhoneHub>().erase();
    await launchApp(tester);
  }
  await waitFor(tester, find.byKey(const Key('welcome.start')));
  await tester.tap(find.byKey(const Key('welcome.start')));
  await waitFor(tester, find.byKey(const Key('add.address')));
  expect(
    GetIt.I<HubSessions>().activeHub?.id,
    GetIt.I<PhoneHub>().hubId,
    reason: 'the hub inside the app',
  );
  expect(camHost, isNotEmpty, reason: 'CAM_HOST: the camera address');
  await tester.enterText(find.byKey(const Key('add.address')), camHost);
  final adding = DateTime.now();
  await tester.tap(find.byKey(const Key('add.useAddress')));
  if (!await addedOnFactoryLogin(tester)) {
    await submitCameraLogin(tester, password: camPassword);
  }
  await waitFor(
    tester,
    find.byKey(const Key('add.done')),
    timeout: const Duration(seconds: 60),
  );
  result(
    'camera added in ${DateTime.now().difference(adding).inMilliseconds} ms',
  );
  await tester.tap(find.byKey(const Key('add.done')));
  await waitFor(
    tester,
    find.byType(CameraTile),
    timeout: const Duration(seconds: 20),
  );
  await pumpFor(tester, const Duration(seconds: 2));
  final cameras = (await hub.cameras()).valueOrNull ?? const [];
  expect(cameras, hasLength(1));
  return cameras.single.id;
}

/// A long press held for real time (on a device, `longPress` can lift
/// before the recognizer's timer fires).
Future<void> holdOn(WidgetTester tester, Finder finder) async {
  final gesture = await tester.startGesture(tester.getCenter(finder));
  await pumpFor(tester, const Duration(milliseconds: 900));
  await gesture.up();
  await pumpFor(tester, const Duration(milliseconds: 300));
}

/// From the cameras: a long press on the camera, then Settings.
Future<void> openCameraSettings(WidgetTester tester) async {
  await holdOn(tester, find.byType(CameraTile).first);
  await tapOn(tester, find.byKey(const Key('cameraActions.settings')));
  await waitFor(tester, find.byKey(const Key('cameraSettings.name')));
  await pumpFor(tester, const Duration(seconds: 1));
}

/// Taps a row of Camera settings (built lazily: scrolled to first) and
/// waits for [ready] on the page it opens.
Future<void> openRow(
  WidgetTester tester,
  String rowKey,
  Finder ready, {
  Duration timeout = const Duration(seconds: 40),
}) async {
  final row = find.byKey(Key(rowKey));
  await reveal(tester, row);
  await tester.tap(row.hitTestable().first);
  await waitFor(tester, ready, timeout: timeout);
  await pumpFor(tester, const Duration(seconds: 1));
}

/// The page's back button, then a moment for the page to leave.
Future<void> back(WidgetTester tester) async {
  await tester.pageBack();
  await pumpFor(tester, const Duration(milliseconds: 1200));
}

/// The mean brightness (0–255) of a JPEG in a box given as fractions of
/// the picture, and over the whole picture.
Future<({double box, double whole})> brightness(
  Uint8List jpeg, {
  required double left,
  required double top,
  required double right,
  required double bottom,
}) async {
  final codec = await ui.instantiateImageCodec(jpeg);
  final frame = await codec.getNextFrame();
  final image = frame.image;
  final data = (await image.toByteData(format: ui.ImageByteFormat.rawRgba))!;
  final w = image.width;
  final h = image.height;
  var inSum = 0.0;
  var inN = 0;
  var allSum = 0.0;
  var allN = 0;
  // Every 4th pixel each way is plenty for a mean.
  for (var y = 0; y < h; y += 4) {
    for (var x = 0; x < w; x += 4) {
      final i = (y * w + x) * 4;
      final v =
          0.299 * data.getUint8(i) +
          0.587 * data.getUint8(i + 1) +
          0.114 * data.getUint8(i + 2);
      allSum += v;
      allN++;
      if (x >= left * w && x < right * w && y >= top * h && y < bottom * h) {
        inSum += v;
        inN++;
      }
    }
  }
  image.dispose();
  return (box: inSum / inN, whole: allSum / allN);
}
