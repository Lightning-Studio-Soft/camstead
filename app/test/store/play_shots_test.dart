@Tags(['golden'])
library;

import 'dart:io';
import 'dart:ui' as ui;

import 'package:alchemist/alchemist.dart';
import 'package:camstead/bootstrap.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/app_info/app_info.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/di/core_module.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/builtin_palettes.dart';
import 'package:camstead/core/theme/theme_engine.dart';
import 'package:camstead/features/cameras/data/camera_cache.dart';
import 'package:camstead/features/live/data/demo_live_engine.dart';
import 'package:camstead/features/live/live_module.dart';
import 'package:camstead/features/onboarding/presentation/cubit/setup_guide_cubit.dart';
import 'package:camstead/features/pairing/presentation/widgets/scanner_view.dart';
import 'package:clock/clock.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fake_phone_hub.dart';
import '../helpers/fake_video.dart';
import '../helpers/test_app.dart';

/// Google Play pictures for the store listing (docs/qa/2026-12-15-play-pictures):
/// the real app, paired with a fake hub that has four working cameras (Front
/// Door, Driveway, Backyard, Living Room) whose pictures are frames of our own
/// computer-made scenes (no real home). Android phone (1080 x 1920) and a 10"
/// tablet (2560 x 1600), Lagoon, Monday 14 December 9:41 in New York.
///
/// It writes raw screens, not goldens, and needs two folders, so it skips
/// without them (and off Linux, like every golden):
///   CAMSTEAD_STORE_SCENES  frames of the scenes (`scenes.sh` makes them)
///   CAMSTEAD_STORE_OUT     where `<device>/<name>.png` go (`frames.py` frames them)
/// Run: `docs/qa/2026-12-15-play-pictures/README.md`.
const _scenesVar = 'CAMSTEAD_STORE_SCENES';
const _outVar = 'CAMSTEAD_STORE_OUT';
final String? _scenes = Platform.environment[_scenesVar];
final String? _out = Platform.environment[_outVar];

/// Monday 2026-12-14 09:41 in New York (EST, UTC-5).
final _now = DateTime.utc(2026, 12, 14, 14, 41);
const _clockText = '9:41';
final GlobalKey _frame = GlobalKey(debugLabel: 'play.frame');

class _Device {
  const _Device(this.name, this.size, this.ratio, this.statusBar, this.inset);
  final String name;
  final Size size;
  final double ratio;
  final double statusBar;

  /// How far the status bar keeps its clock and icons from the screen's edges
  /// (a phone's rounded corners, drawn by the picture's frame, cover more).
  final double inset;
}

const _devices = [
  _Device('phone', Size(1080, 1920), 2.625, 24, 40),
  // A 10" tablet on its side, 1280 x 800 dp: the app's two panes.
  _Device('tablet', Size(2560, 1600), 2, 24, 16),
];

void main() {
  // Linux only like every golden, and only with the two folders.
  final skip = !Platform.isLinux || _scenes == null || _out == null;

  setUpAll(() async {
    await loadFonts();
    FakeVideoPlatform.install();
  });
  tearDown(resetTestApp);

  for (final d in _devices) {
    group(d.name, () {
      _test('01_cameras', d, skip, (t, s) async {
        // Two panes: a camera beside the list, not the first one twice.
        if (d.name == 'tablet') await _openCamera(t, DemoHub.yardId);
        await s.shot('01_cameras');
      });

      _test('02_live', d, skip, (t, s) async {
        await _openCamera(t, DemoHub.doorId);
        await s.shot('02_live');
      });

      _test('03_alerts', d, skip, (t, s) async {
        if (d.name == 'tablet') {
          // Settings, Alerts: every camera's alerts in the second pane.
          await t.tap(find.byKey(const Key('tab.settings')));
          await settle(t);
          await t.tap(find.byKey(const Key('settings.alerts')));
          await settle(t);
        } else {
          await _openAlerts(t, DemoHub.garageId);
        }
        await s.shot('03_alerts');
      });

      // The tablet's History opens a clip in its second pane: not drawn here.
      if (d.name == 'phone') {
        _test('04_history', d, skip, (t, s) async {
          await t.tap(find.byKey(const Key('tab.history')));
          await settle(t);
          await s.shot('04_history');
        });
      }

      _test('05_homeaway', d, skip, (t, s) async {
        await t.tap(find.byKey(const Key('tab.settings')));
        await settle(t);
        await t.tap(find.byKey(const Key('settings.homeAway')));
        await settle(t);
        await s.shot('05_homeaway');
      });

      if (d.name == 'phone') {
        _test('06_snooze', d, skip, dark: true, (t, s) async {
          await _openAlerts(t, DemoHub.garageId);
          await t.tap(find.byKey(const Key('alerts.snooze.hour')));
          await settle(t);
          await s.shot('06_snooze');
        });
      }

      _test('07_storage', d, skip, (t, s) async {
        await t.tap(find.byKey(const Key('tab.settings')));
        await settle(t);
        if (d.name == 'phone') {
          await t.ensureVisible(find.byKey(const Key('settings.storage')));
          await settle(t);
        }
        await t.tap(find.byKey(const Key('settings.storage')));
        await settle(t);
        await s.shot('07_storage');
      });

      _test('08_dark', d, skip, dark: true, (t, s) async {
        await s.shot('08_dark');
      });
    });
  }
}

void _test(
  String name,
  _Device device,
  bool skip,
  Future<void> Function(WidgetTester, _Shooter) body, {
  bool dark = false,
}) => testWidgets(name, (tester) async {
  // Real shadows (flutter_test draws them as solid blocks).
  final shadows = debugDisableShadows;
  debugDisableShadows = false;
  if (dark) {
    tester.platformDispatcher.platformBrightnessTestValue = Brightness.dark;
  }
  try {
    await _pumpApp(tester, device, dark: dark);
    await body(tester, _Shooter(tester, device));
    await closeTestApp(tester);
  } finally {
    debugDisableShadows = shadows;
    tester.platformDispatcher.clearPlatformBrightnessTestValue();
  }
}, skip: skip);

Future<void> _openCamera(WidgetTester tester, String id) async {
  final tile = find.byKey(Key('camera.$id'));
  await tester.ensureVisible(tile);
  await settle(tester);
  await tester.tap(tile);
  await settle(tester);
}

Future<void> _openAlerts(WidgetTester tester, String id) async {
  await _openCamera(tester, id);
  await tester.tap(find.byKey(const Key('live.alerts')));
  await settle(tester);
}

/// The four cameras, all online, named as in the listing. The scenes are the
/// demo hub's pictures by name: `door` (Front Door), `yard` (Driveway, with a
/// vehicle), `garage` (Backyard) and `living` (Living Room, with a pet).
List<Camera> _cameras(DateTime now) {
  final demo = {for (final c in DemoHub.cameras(now)) c.id: c};
  const main = StreamInfo(
    id: 'main',
    codec: 'h264',
    width: 1920,
    height: 1080,
    fps: 20,
    bitrateKbps: 3072,
  );
  const sub = StreamInfo(
    id: 'sub',
    codec: 'h264',
    width: 896,
    height: 504,
    fps: 10,
    bitrateKbps: 1024,
  );
  return [
    demo[DemoHub.doorId]!.copyWith(
      lastEventAt: now.subtract(const Duration(minutes: 49)),
      activity: const {'motion': false, 'person': false, 'visitor': false},
    ),
    demo[DemoHub.yardId]!.copyWith(
      name: 'Driveway',
      capabilities: const CameraCapabilities(
        snapshot: true,
        detections: [Detection.motion, Detection.person, Detection.vehicle],
      ),
      streams: const [main, sub],
      lastEventAt: now.subtract(const Duration(hours: 1, minutes: 10)),
      activity: const {'motion': false, 'person': false, 'vehicle': false},
    ),
    demo[DemoHub.garageId]!.copyWith(
      name: 'Backyard',
      status: CameraStatus.online,
      capabilities: const CameraCapabilities(
        snapshot: true,
        detections: [Detection.motion, Detection.person, Detection.pet],
      ),
      streams: const [main, sub],
      lastEventAt: now.subtract(const Duration(hours: 3, minutes: 29)),
      activity: const {'motion': false, 'person': false, 'pet': false},
    ),
    demo[DemoHub.livingId]!.copyWith(
      lastEventAt: now.subtract(const Duration(hours: 2, minutes: 21)),
      activity: const {'motion': false, 'person': false, 'pet': false},
    ),
  ];
}

/// Today and yesterday, newest first, each with the picture its card says.
List<HubEvent> _events(DateTime now) {
  var n = 0;
  HubEvent at(
    String camera,
    String kind,
    Duration ago, {
    int seconds = 20,
    bool clip = true,
  }) {
    n++;
    final id =
        '0192a8f0-0000-7000-8000-${(0xe0000 + n).toRadixString(16).padLeft(12, '0')}';
    final withClip = clip && DemoHub.clipAsset(camera, kind) != null;
    // Half a minute in, so a card's minute and its "ago" agree.
    final start = now.subtract(ago).add(const Duration(seconds: 30));
    return HubEvent(
      id: id,
      cameraId: camera,
      kind: kind,
      startedAt: start,
      endedAt: start.add(Duration(seconds: seconds)),
      hasSnapshot: true,
      hasClip: withClip,
      clipId: withClip ? DemoHub.clipIdFor(id) : null,
    );
  }

  return [
    at(
      DemoHub.doorId,
      Detection.visitor,
      const Duration(minutes: 49),
      seconds: 34,
    ),
    at(
      DemoHub.yardId,
      Detection.vehicle,
      const Duration(hours: 1, minutes: 10),
      seconds: 36,
    ),
    at(DemoHub.livingId, Detection.pet, const Duration(hours: 2, minutes: 21)),
    at(DemoHub.garageId, Detection.pet, const Duration(hours: 3, minutes: 29)),
    at(DemoHub.doorId, Detection.person, const Duration(hours: 5, minutes: 40)),
    at(
      DemoHub.yardId,
      Detection.vehicle,
      const Duration(hours: 17, minutes: 12),
    ),
    at(
      DemoHub.doorId,
      Detection.visitor,
      const Duration(hours: 18, minutes: 25),
    ),
    at(DemoHub.livingId, Detection.pet, const Duration(hours: 22, minutes: 4)),
    at(DemoHub.garageId, Detection.pet, const Duration(hours: 28, minutes: 30)),
    at(
      DemoHub.yardId,
      Detection.vehicle,
      const Duration(hours: 31, minutes: 50),
    ),
    at(
      DemoHub.doorId,
      Detection.person,
      const Duration(hours: 40, minutes: 15),
    ),
  ];
}

/// The demo hub's content as a real hub: no demo banner, no groups (a plain
/// grid of the four cameras).
class _StoreHub extends FakeHubRepository {
  _StoreHub({
    required super.clock,
    required super.bundle,
    required super.cameras,
    required super.events,
  });

  @override
  bool get isDemo => false;

  @override
  Future<Result<List<Group>>> groups() async => const Ok([]);

  // The household's phones are Android ones here, like this one.
  @override
  Future<Result<List<Device>>> devices() async =>
      switch (await super.devices()) {
        Ok(:final value) => Ok([
          for (final d in value)
            d.copyWith(name: d.name.replaceAll('iPhone', 'Pixel')),
        ]),
        final other => other,
      };
}

/// Pictures from the scenes folder in place of the demo ones, everything else
/// from the app's own assets.
class _SceneBundle extends CachingAssetBundle {
  @override
  Future<ByteData> load(String key) {
    const demo = 'assets/demo/';
    if (key.startsWith(demo) && key.endsWith('.png')) {
      final file = File('$_scenes/${key.substring(demo.length)}');
      if (file.existsSync()) return _bytes(file);
    }
    final plain = File(key);
    if (plain.existsSync()) return _bytes(plain);
    return rootBundle.load(key);
  }

  // Synchronous: a real file read never completes under fake async.
  Future<ByteData> _bytes(File f) =>
      SynchronousFuture(ByteData.sublistView(f.readAsBytesSync()));
}

Future<void> _pumpApp(
  WidgetTester tester,
  _Device device, {
  required bool dark,
}) async {
  tester.view
    ..physicalSize = device.size
    ..devicePixelRatio = device.ratio
    ..padding = FakeViewPadding(top: device.statusBar * device.ratio)
    ..viewPadding = FakeViewPadding(top: device.statusBar * device.ratio);
  addTearDown(tester.view.reset);
  final bundle = _SceneBundle();
  final app = await tester.runAsync(() async {
    CsToastController.global.reset();
    await GetIt.I.reset();
    // The offer to lock the app has been answered.
    SharedPreferences.setMockInitialValues({
      LocalPrefs.kLockOffered: true,
      // The setup guide is done with (hidden from its own menu).
      SetupGuideCubit.dismissedKey(DemoHub.hubId): true,
    });
    final secrets = MemorySecretStore();
    final fixed = Clock.fixed(_now);
    final hub = _StoreHub(
      clock: fixed,
      bundle: bundle,
      cameras: _cameras(_now),
      events: _events(_now),
    );
    // A hub as a household sets it up: its clips on the hub, Away in office
    // hours and Home at night, in New York.
    await hub.setStorageTarget(const StorageTarget());
    await hub.setAutomation(
      const ModeAutomation(
        schedule: [
          ScheduleRule(
            days: [
              Weekday.mon,
              Weekday.tue,
              Weekday.wed,
              Weekday.thu,
              Weekday.fri,
            ],
            start: '09:00',
            end: '17:30',
            mode: HubMode.away,
          ),
          ScheduleRule(
            days: Weekday.values,
            start: '22:00',
            end: '07:00',
            mode: HubMode.home,
          ),
        ],
        timeZone: 'America/New_York',
      ),
    );
    GetIt.I
      ..registerSingleton<ScannerBuilder>(
        (context, onCode) => const ColoredBox(color: Color(0xFF000000)),
      )
      ..registerSingleton<LiveEngineFactory>(
        (hub) => DemoLiveEngine(hub, connectDelay: Duration.zero),
      )
      // Alerts are allowed on this phone.
      ..registerSingleton<AlertPermission>(
        FakeAlertPermission(access: AlertAccess.on),
      );
    final app = await prepareApp(
      Env.test(),
      overrides: CoreOverrides(
        database: AppDatabase.memory(),
        secrets: secrets,
        prefs: await LocalPrefs.open(),
        clock: AppClock(fixed),
        appInfo: const AppInfo(version: '1.0.6', build: '32'),
        sharer: RecordingSharer(),
        demoLatency: Duration.zero,
        openHub: (
          _,
          _, {
          required onAddressChanged,
          required onUnauthorized,
          required onReachChanged,
        }) => hub,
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
    await GetIt.I<HubSessions>().addPaired(
      PairedHub(
        id: DemoHub.hubId,
        name: 'Home',
        addresses: const [],
        fingerprint: 'Zm9vYmFyYmF6cXV4Zm9vYmFyYmF6cXV4Zm9vYmFyYmE',
        publicKey: DemoHub.publicKey,
        deviceId: '0192a8f0-0000-7000-8000-00000000dd01',
        role: HubRole.owner,
        pairedAt: _now.subtract(const Duration(days: 12)),
      ),
      'token',
    );
    return app;
  });
  await tester.pumpWidget(
    DefaultAssetBundle(
      bundle: bundle,
      child: _Framed(device: device, dark: dark, child: app!),
    ),
  );
  await settle(tester);
  // "I'm away" on the Cameras tab, like the approved iPhone pictures.
  await tester.tap(find.byKey(const Key('mode.away')));
  await settle(tester);
}

class _Shooter {
  _Shooter(this.tester, this.device);
  final WidgetTester tester;
  final _Device device;

  /// Decodes every picture on screen, lets the frame settle, and writes the
  /// phone's screen at full resolution.
  Future<void> shot(String name) async {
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
    await tester.runAsync(() async {
      final image = await boundary.toImage(pixelRatio: device.ratio);
      final data = await image.toByteData(format: ui.ImageByteFormat.png);
      image.dispose();
      final file = File('$_out/${device.name}/$name.png');
      file.parent.createSync(recursive: true);
      file.writeAsBytesSync(data!.buffer.asUint8List());
    });
  }
}

/// The app under a clean Android status bar (9:41, full Wi-Fi, signal and
/// battery; no gesture bar).
class _Framed extends StatelessWidget {
  const _Framed({
    required this.device,
    required this.dark,
    required this.child,
  });
  final _Device device;
  final bool dark;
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
            height: device.statusBar,
            child: Theme(
              data: ThemeEngine.build(
                dark ? BuiltinPalettes.lagoonNight : BuiltinPalettes.lagoon,
                const Appearance(),
              ),
              child: _StatusBar(inset: device.inset),
            ),
          ),
        ],
      ),
    ),
  );
}

class _StatusBar extends StatelessWidget {
  const _StatusBar({required this.inset});
  final double inset;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final ink = t.colors.ink;
    return Padding(
      padding: EdgeInsets.symmetric(horizontal: inset),
      child: Row(
        children: [
          Text(_clockText, style: t.text.label.copyWith(color: ink)),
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
