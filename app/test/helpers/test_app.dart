import 'package:camstead/bootstrap.dart';
import 'package:camstead/core/app_info/app_info.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/design/cs_toast.dart';
import 'package:camstead/core/di/core_module.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/gallery/gallery_saver.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/legal/terms.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/cameras/data/camera_cache.dart';
import 'package:camstead/features/live/data/demo_live_engine.dart';
import 'package:camstead/features/live/live_module.dart';
import 'package:camstead/features/pairing/presentation/widgets/scanner_view.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'fakes.dart';

/// The phone's plugins the app listens to from its start, saying nothing.
/// Without them "no such plugin" comes back in real time: on a slow machine
/// in the middle of a test, which then fails.
void _quietPlugins() {
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
  for (final name in const [
    'dev.fluttercommunity.plus/connectivity_status',
    'com.llfbandit.app_links/events',
  ]) {
    messenger.setMockStreamHandler(
      EventChannel(name),
      MockStreamHandler.inline(onListen: (_, _) {}),
    );
  }
}

/// Builds the real app (core + every module + router) on an in-memory
/// database, memory secrets, the demo hub reading pictures from disk, an
/// instant demo live engine and no camera scanner. Call [resetTestApp] in
/// tearDown. [secrets] and [database] may hold hubs paired before.
Future<Widget> buildTestApp({
  Map<String, Object> prefs = const {},
  String? initialLocation,
  Env? env,
  MemorySecretStore? secrets,
  AppDatabase? database,
  HubOpener? openHub,
}) async {
  _quietPlugins();
  CsToastController.global.reset();
  await GetIt.I.reset();
  // The terms were agreed to (a test about them passes its own value).
  SharedPreferences.setMockInitialValues({
    LocalPrefs.kTermsVersion: kTermsVersion,
    ...prefs,
  });
  final kept = secrets ?? MemorySecretStore();
  GetIt.I
    ..registerSingleton<ScannerBuilder>(
      (context, onCode) => const ColoredBox(color: Color(0xFF000000)),
    )
    ..registerSingleton<LiveEngineFactory>(
      (hub) => DemoLiveEngine(hub, connectDelay: Duration.zero),
    );
  final app = await prepareApp(
    env ?? Env.test(),
    initialLocation: initialLocation,
    overrides: CoreOverrides(
      database: database ?? AppDatabase.memory(),
      secrets: kept,
      openHub: openHub,
      prefs: await LocalPrefs.open(),
      clock: AppClock(testClock),
      appInfo: const AppInfo(version: '0.1.0', build: '1'),
      sharer: RecordingSharer(),
      gallery: RecordingGallerySaver(),
      demoLatency: Duration.zero,
      openDemo: fakeHub,
      deviceIdentity: DeviceIdentity(
        secrets: kept,
        deviceName: () async => 'Test phone',
        platform: 'android',
      ),
    ),
  );
  // Drift inside the fake-async zone never completes: cache in memory.
  GetIt.I
    ..unregister<CameraCache>()
    ..registerSingleton<CameraCache>(MemoryCameraCache());
  return app;
}

/// Builds the app outside the fake-async zone (assets, drift) and pumps it.
Future<void> pumpTestApp(
  WidgetTester tester, {
  Map<String, Object> prefs = const {},
  String? initialLocation,
}) async {
  tester.view
    ..physicalSize = const Size(1170, 2532)
    ..devicePixelRatio = 3;
  addTearDown(tester.view.reset);
  final app = await tester.runAsync(
    () => buildTestApp(prefs: prefs, initialLocation: initialLocation),
  );
  await tester.pumpWidget(app!);
  await settle(tester);
}

/// Pumps frames for [time] (screens with endless motion never "settle").
Future<void> settle(
  WidgetTester tester, [
  Duration time = const Duration(seconds: 2),
]) async {
  for (
    var t = Duration.zero;
    t < time;
    t += const Duration(milliseconds: 100)
  ) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

/// Ends a whole-app test: lets toasts time out, then unmounts so cubits
/// close and cancel their timers while fake time still runs.
Future<void> closeTestApp(WidgetTester tester) async {
  await tester.pump(const Duration(seconds: 8));
  await tester.pumpWidget(const SizedBox.shrink());
  await tester.pump(const Duration(seconds: 1));
}

Future<void> resetTestApp() => GetIt.I.reset(dispose: false);
