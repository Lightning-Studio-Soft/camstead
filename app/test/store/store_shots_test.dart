@Tags(['golden'])
library;

import 'dart:async';
import 'dart:io';

import 'package:alchemist/alchemist.dart';
import 'package:camstead/bootstrap.dart';
import 'package:camstead/core/app_info/app_info.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/di/core_module.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/builtin_palettes.dart';
import 'package:camstead/core/theme/theme_engine.dart';
import 'package:camstead/features/cameras/data/camera_cache.dart';
import 'package:camstead/features/live/data/demo_live_engine.dart';
import 'package:camstead/features/live/live_module.dart';
import 'package:camstead/features/pairing/presentation/widgets/scanner_view.dart';
import 'package:camstead/features/plans/plans_routes.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../features/plans/plans_fakes.dart';
import '../helpers/fake_phone_hub.dart';
import '../helpers/fake_video.dart';
import '../helpers/fakes.dart';
import '../helpers/test_app.dart';

/// Google Play phone screenshots (docs/qa/2026-10-13-store-listing): the
/// real app in demo mode (drawn cameras, no real home), Lagoon, rendered at
/// 1080 × 1920 (a 411 dp wide phone at 2.625) with a clean status bar.
/// Update with `fvm flutter test --update-goldens test/store/store_shots_test.dart`
/// (TZ=America/New_York, like `make goldens`).
const _physical = Size(1080, 1920);
const _ratio = 2.625;
const _statusBar = 24.0;
const _out = '../../../docs/qa/2026-10-13-store-listing';
final GlobalKey _frame = GlobalKey(debugLabel: 'store.frame');

void main() {
  setUpAll(() async {
    // Real fonts (alchemist loads them for its own goldens).
    await loadFonts();
    FakeVideoPlatform.install();
  });
  tearDown(resetTestApp);

  _storeTest('welcome', (tester) async {
    await _pumpApp(tester);
    await tester.ensureVisible(find.byKey(const Key('welcome.demo')));
    await settle(tester);
    await _shot(tester, '03_phone_06_welcome');
    await closeTestApp(tester);
  });

  _storeTest('cameras', (tester) async {
    await _pumpApp(tester);
    await _demo(tester);
    await _shot(tester, '03_phone_01_cameras');
    await closeTestApp(tester);
  });

  _storeTest('live view', (tester) async {
    await _pumpApp(tester);
    await _demo(tester);
    // The home's status line and cards push the tile below the fold.
    await tester.ensureVisible(
      find.byKey(const Key('camera.${DemoHub.livingId}')),
    );
    await settle(tester);
    await tester.tap(find.byKey(const Key('camera.${DemoHub.livingId}')));
    await settle(tester);
    await _shot(tester, '03_phone_02_live');
    await closeTestApp(tester);
  });

  _storeTest('history', (tester) async {
    await _pumpApp(tester);
    await _demo(tester);
    await tester.tap(find.byKey(const Key('tab.history')));
    await settle(tester);
    await _shot(tester, '03_phone_03_history');
    await closeTestApp(tester);
  });

  _storeTest('home and away', (tester) async {
    await _pumpApp(tester);
    await _demo(tester);
    await tester.tap(find.byKey(const Key('tab.settings')));
    await settle(tester);
    await tester.tap(find.byKey(const Key('settings.homeAway')));
    await settle(tester);
    // This phone shares its Wi-Fi presence (the household rule is on).
    await tester.tap(find.byKey(const Key('homeAway.share')));
    await settle(tester);
    await _shot(tester, '03_phone_04_home_away');
    await closeTestApp(tester);
  });

  _storeTest('camstead plus', (tester) async {
    await _pumpApp(tester);
    await _demo(tester);
    await tester.tap(find.byKey(const Key('tab.settings')));
    await settle(tester);
    // Settings → Camstead Plus (store builds have CLOUD_URL): a signed-in
    // free account, the US prices of ADR 0016 from a fake store, and no
    // launch offer.
    GetIt.I
      ..unregister<PlansCubit>()
      ..registerSingleton<PlansCubit>(
        SeededPlans(plansState(offer: closedOffer)),
      );
    unawaited(GetIt.I<GoRouter>().push<void>(PlansPaths.plus));
    await settle(tester);
    await _shot(tester, '03_phone_05_plus');
    await closeTestApp(tester);
  });
}

void _phoneView(WidgetTester tester) {
  tester.view
    ..physicalSize = _physical
    ..devicePixelRatio = _ratio
    ..padding = const FakeViewPadding(top: _statusBar * _ratio)
    ..viewPadding = const FakeViewPadding(top: _statusBar * _ratio);
  addTearDown(tester.view.reset);
}

/// The whole app (core, every module, the router) as `buildTestApp` makes
/// it, with "Phone only" available, in the status bar frame.
Future<void> _pumpApp(WidgetTester tester) async {
  _phoneView(tester);
  final app = await tester.runAsync(() async {
    CsToastController.global.reset();
    await GetIt.I.reset();
    SharedPreferences.setMockInitialValues({});
    final secrets = MemorySecretStore();
    GetIt.I
      ..registerSingleton<ScannerBuilder>(
        (context, onCode) => const ColoredBox(color: Color(0xFF000000)),
      )
      ..registerSingleton<LiveEngineFactory>(
        (hub) => DemoLiveEngine(hub, connectDelay: Duration.zero),
      );
    final app = await prepareApp(
      Env.test(),
      overrides: CoreOverrides(
        database: AppDatabase.memory(),
        secrets: secrets,
        prefs: await LocalPrefs.open(),
        clock: AppClock(testClock),
        appInfo: const AppInfo(version: '1.0.0', build: '1'),
        sharer: RecordingSharer(),
        demoLatency: Duration.zero,
        openDemo: fakeHub,
        timeZone: const LocalTimeZone('America/New_York'),
        phoneHub: FakePhoneHub(),
        deviceIdentity: DeviceIdentity(
          secrets: secrets,
          deviceName: () async => 'Pixel 9',
          platform: 'android',
        ),
      ),
    );
    GetIt.I
      ..unregister<CameraCache>()
      ..registerSingleton<CameraCache>(MemoryCameraCache());
    return app;
  });
  await tester.pumpWidget(_Framed(child: app!));
  await settle(tester);
}

/// Welcome → Try demo.
Future<void> _demo(WidgetTester tester) async {
  final demo = find.byKey(const Key('welcome.demo'));
  await tester.ensureVisible(demo);
  await settle(tester);
  await tester.tap(demo);
  await settle(tester);
  expect(GetIt.I<GoRouter>().state.matchedLocation, AppRoutes.cameras);
}

/// Decodes every picture on screen, lets the frame settle, and compares the
/// framed phone at full resolution with its file.
Future<void> _shot(WidgetTester tester, String name) async {
  await tester.runAsync(() async {
    await Future.wait([
      for (final element in find.byType(Image).evaluate())
        precacheImage((element.widget as Image).image, element),
    ]);
  });
  await settle(tester, const Duration(seconds: 1));
  final boundary = tester.renderObject<RenderRepaintBoundary>(
    find.byKey(_frame),
  );
  final image = await tester.runAsync(
    () => boundary.toImage(pixelRatio: _ratio),
  );
  await expectLater(image, matchesGoldenFile('$_out/$name.png'));
  image!.dispose();
}

/// The phone: the app under a clean Android status bar (the app's clock,
/// full Wi-Fi and battery).
class _Framed extends StatelessWidget {
  const _Framed({required this.child});
  final Widget child;

  @override
  Widget build(BuildContext context) => RepaintBoundary(
    key: _frame,
    child: Directionality(
      textDirection: TextDirection.ltr,
      child: Stack(
        children: [
          Positioned.fill(child: child),
          Positioned(
            top: 0,
            left: 0,
            right: 0,
            height: _statusBar,
            child: Theme(
              data: ThemeEngine.build(
                BuiltinPalettes.lagoon,
                const Appearance(),
              ),
              child: const _StatusBar(),
            ),
          ),
        ],
      ),
    ),
  );
}

class _StatusBar extends StatelessWidget {
  const _StatusBar();

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final now = testNow.toLocal();
    final hour = now.hour % 12 == 0 ? 12 : now.hour % 12;
    final time = '$hour:${now.minute.toString().padLeft(2, '0')}';
    final ink = t.colors.ink;
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: CsSpace.s16),
      child: Row(
        children: [
          Text(time, style: t.text.label.copyWith(color: ink)),
          const Spacer(),
          Icon(CsIconsFill.wifiHigh, size: 15, color: ink),
          const SizedBox(width: CsSpace.s4),
          Icon(CsIconsFill.cellSignalFull, size: 15, color: ink),
          const SizedBox(width: CsSpace.s4),
          Icon(CsIconsFill.batteryFull, size: 17, color: ink),
        ],
      ),
    );
  }
}

/// Linux only, like the other goldens (other hosts draw fonts differently),
/// with real shadows (flutter_test draws them as solid blocks).
void _storeTest(String name, WidgetTesterCallback body) =>
    testWidgets(name, (tester) async {
      final shadows = debugDisableShadows;
      debugDisableShadows = false;
      try {
        await body(tester);
      } finally {
        debugDisableShadows = shadows;
      }
    }, skip: !Platform.isLinux);
