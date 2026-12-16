import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/network/phone_network.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/cameras/data/camera_cache.dart';
import 'package:camstead/features/cameras/presentation/cubit/cameras_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/cameras_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_tile.dart';
import 'package:camstead/features/settings/presentation/widgets/needs_hub_sheet.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';

class _Seeded extends CamerasCubit {
  _Seeded(CamerasState s)
    : super(hub: fakeHub(), cache: MemoryCameraCache(), clock: testClock) {
    emit(s);
  }

  @override
  Future<void> refresh() async {}
}

/// Phone only away from home (ADR 0048): one calm line with the ways to
/// watch from anywhere, tiles that say "Out of reach", and nothing of the
/// kind with a hub at home.
void main() {
  final l = lookupAppLocalizations(const Locale('en'));
  late ThemeCubit themes;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    final prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    themes = await themeCubit(prefs);
  });
  tearDown(GetIt.I.reset);

  CamerasState state({
    required bool phoneOnly,
    PhoneNetwork network = PhoneNetwork.mobile,
    CameraStatus status = CameraStatus.offline,
  }) => CamerasState(
    status: CamerasStatus.ready,
    hub: DemoHub.hub(testNow, cameraCount: 2),
    cameras: [
      for (final c in DemoHub.cameras(testNow).take(2))
        c.copyWith(status: status),
    ],
    link: HubLink.online,
    network: network,
    phoneOnly: phoneOnly,
  );

  Future<void> show(WidgetTester tester, CamerasState s) async {
    tester.view
      ..physicalSize = const Size(1170, 2532)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      themedApp(
        const CamerasView(),
        providers: [
          BlocProvider<ThemeCubit>.value(value: themes),
          BlocProvider<CamerasCubit>(create: (_) => _Seeded(s)),
        ],
      ),
    );
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  testWidgets('away: the line, Out of reach, and the ways to a hub', (
    tester,
  ) async {
    await show(tester, state(phoneOnly: true));
    expect(find.byKey(const Key('cameras.away')), findsOneWidget);
    expect(find.text(l.networkAwayTitle), findsOneWidget);
    expect(find.text(l.networkAwayHelper), findsOneWidget);
    expect(find.text(l.networkOutOfReach), findsNWidgets(2));
    expect(find.text(l.camerasOffline), findsNothing);
    // Hub setup, under the words (ADR 0103).
    expect(find.byKey(const Key('cameras.away.setUpHub')), findsOneWidget);
    expect(find.text(l.pairingSetUpHub), findsOneWidget);

    await tester.tap(find.byKey(const Key('cameras.away.info')));
    for (var i = 0; i < 8; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    expect(find.text(l.networkHubOnlyAway), findsOneWidget);
    expect(find.byKey(const Key('needsHub.computer')), findsOneWidget);
    expect(find.text(l.settingsHubOnlyOldPhone), findsOneWidget);
  });

  testWidgets('cameras being tried again off the Wi-Fi: still away', (
    tester,
  ) async {
    await show(tester, state(phoneOnly: true, status: CameraStatus.connecting));
    expect(find.byKey(const Key('cameras.away')), findsOneWidget);
    expect(find.text(l.networkOutOfReach), findsNWidgets(2));
  });

  testWidgets('back on Wi-Fi: Connecting at once, no line', (tester) async {
    await show(
      tester,
      state(
        phoneOnly: true,
        network: PhoneNetwork.wifi,
        status: CameraStatus.connecting,
      ),
    );
    expect(find.byKey(const Key('cameras.away')), findsNothing);
    expect(find.text(l.camerasConnecting), findsNWidgets(2));
  });

  testWidgets('a hub at home: Offline, never the away line', (tester) async {
    await show(tester, state(phoneOnly: false));
    expect(find.byKey(const Key('cameras.away')), findsNothing);
    expect(find.byKey(const Key('cameras.away.setUpHub')), findsNothing);
    expect(find.text(l.camerasOffline), findsNWidgets(2));
    expect(find.text(l.networkOutOfReach), findsNothing);
  });

  testWidgets("a tile's label says why, for screen readers too", (
    tester,
  ) async {
    const camera = Camera(
      id: 'c1',
      name: 'Garden',
      brand: 'rtsp',
      host: '',
      status: CameraStatus.online,
      capabilities: CameraCapabilities(),
    );
    Future<void> tile(CameraStatus status, {bool away = false}) =>
        tester.pumpWidget(
          themedApp(
            Center(
              child: SizedBox(
                width: 180,
                child: CameraTile(
                  camera: camera.copyWith(status: status),
                  bytes: null,
                  snapshotAt: null,
                  layout: GridLayout.grid,
                  overlays: const TileOverlays(),
                  now: testNow,
                  away: away,
                ),
              ),
            ),
          ),
        );
    final handle = tester.ensureSemantics();
    await tile(CameraStatus.connecting);
    expect(
      find.bySemanticsLabel('${camera.name}, ${l.camerasConnecting}'),
      findsOneWidget,
    );
    await tile(CameraStatus.offline, away: true);
    expect(
      find.bySemanticsLabel('${camera.name}, ${l.networkOutOfReach}'),
      findsOneWidget,
    );
    await tile(CameraStatus.online, away: true);
    expect(find.bySemanticsLabel(camera.name), findsOneWidget);
    handle.dispose();
  });

  testWidgets('away viewing: another phone at home, not this one', (
    tester,
  ) async {
    await tester.pumpWidget(
      themedApp(
        Scaffold(
          body: NeedsHubBody(
            feature: HubOnly.awayViewing,
            canBeHome: true,
            cardPath: '/card',
            onGo: (_) {},
          ),
        ),
      ),
    );
    expect(find.text(l.networkHubOnlyAway), findsOneWidget);
    expect(find.byKey(const Key('needsHub.thisPhone')), findsNothing);
    expect(find.text(l.settingsHubOnlyOldPhone), findsOneWidget);
    expect(find.byKey(const Key('needsHub.card')), findsNothing);
  });
}
