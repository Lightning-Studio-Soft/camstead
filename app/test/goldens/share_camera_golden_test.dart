import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/camera_settings_fixtures.dart';
import '../helpers/fake_live.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _SeededLive extends LiveCubit {
  _SeededLive(HubRepository hub, LiveState s)
    : super(
        hub: hub,
        engine: FakeLiveEngine(),
        sharer: RecordingSharer(),
        clock: testClock,
        cameraId: s.cameraId,
      ) {
    emit(s);
  }
}

/// The camera page's Share row (2026-12-05), scrolled into
/// view: with a hub, and in Phone only, where it needs one.
void main() {
  late FakeHubRepository hub;
  final cameras = DemoHub.cameras(testNow);
  final snapshots = {
    for (final c in cameras.where((c) => c.isOnline))
      c.id: assetBytes(DemoHub.sceneAsset(c.id)),
  };

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    final prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    hub = fakeHub();
  });
  tearDownAll(GetIt.I.reset);

  Widget page(ThemeSpec spec, double scale) => phone(
    spec: spec,
    scale: scale,
    providers: [
      BlocProvider<LiveCubit>(
        create: (_) => _SeededLive(
          hub,
          LiveState(
            cameraId: DemoHub.livingId,
            camera: cameras.first,
            placeholder: snapshots[DemoHub.livingId],
          ),
        ),
      ),
    ],
    CameraView(hub: hub),
  );

  /// Each scenario's page scrolled to its end, where the Share row is (a
  /// lazy list: the end moves as rows are built, so twice).
  Future<void> toShare(WidgetTester tester) async {
    await precacheThenPump(8)(tester);
    final pages = find.descendant(
      of: find.byType(CustomScrollView),
      matching: find.byType(Scrollable),
    );
    for (var pass = 0; pass < 2; pass++) {
      for (final e in pages.evaluate()) {
        final position = (e as StatefulElement).state as ScrollableState;
        position.position.jumpTo(position.position.maxScrollExtent);
      }
      await tester.pump();
    }
    await precacheThenPump(8)(tester);
  }

  group('with a hub', () {
    screenGolden('camera view share', page, pump: toShare);
  });

  group('Phone only', () {
    setUpAll(registerPhoneOnly);
    screenGolden('camera view share phone only', page, pump: toShare);
  });
}
