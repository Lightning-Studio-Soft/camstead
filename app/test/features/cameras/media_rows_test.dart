import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_settings_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/camera_settings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/camera_settings_fixtures.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// Camera settings → the camera's card (Recording), its sounds and its
/// picture and video (Controls), 2026-10-17: only what the camera has.
void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
    await registerCloudEnv();
  });
  tearDown(GetIt.I.reset);

  Future<void> show(
    WidgetTester tester,
    Camera camera, {
    HubRole role = HubRole.owner,
  }) async {
    tester.view
      ..physicalSize = const Size(1170, 6000)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      themedApp(
        BlocProvider<CameraSettingsCubit>(
          create: (_) => SeededCameraSettings(camera, role: role),
          child: const CameraSettingsView(),
        ),
      ),
    );
    await tester.pump();
  }

  Finder row(String k) => find.byKey(Key('cameraSettings.$k'));
  Finder inSection(String section, String k) => find.descendant(
    of: find.byKey(Key('cameraSettings.section.$section')),
    matching: row(k),
  );

  Camera reolink(CameraCapabilities caps) => Camera(
    id: DemoHub.livingId,
    name: 'Living Room',
    brand: 'reolink',
    host: '192.0.2.157',
    status: CameraStatus.online,
    capabilities: caps,
  );

  testWidgets('a camera with its card and sounds: all three, in place', (
    tester,
  ) async {
    await show(tester, fullCamera);
    expect(inSection('recording', 'card'), findsOneWidget);
    expect(inSection('controls', 'sounds'), findsOneWidget);
    expect(inSection('controls', 'display'), findsOneWidget);
    expect(find.text('SD card'), findsOneWidget);
    expect(find.text('Picture and video'), findsOneWidget);
    expect(row('missing'), findsNothing);
  });

  testWidgets("the camera's card is one row, opening one page", (tester) async {
    await show(tester, fullCamera);
    // Not three: its recording settings and week are on the card's page.
    expect(find.text('SD card'), findsOneWidget);
    expect(find.text('Recording, schedule, space'), findsOneWidget);
    expect(find.text('Card schedule'), findsNothing);
    expect(find.text('Record to its card'), findsNothing);
    expect(row('sdSchedule'), findsNothing);
    expect(row('cardPage'), findsNothing);
    // A Reolink recording to a card without a card page of its own (an
    // NVR's channel, say): the same row, for its settings and week.
    await tester.pumpWidget(const SizedBox());
    await show(tester, reolink(const CameraCapabilities(sdCard: true)));
    expect(row('card'), findsOneWidget);
    // Another brand's card isn't set up here.
    await tester.pumpWidget(const SizedBox());
    await show(
      tester,
      const Camera(
        id: DemoHub.yardId,
        name: 'Yard',
        brand: 'onvif',
        host: '192.168.1.20',
        status: CameraStatus.online,
        capabilities: CameraCapabilities(sdCard: true),
      ),
    );
    expect(row('card'), findsNothing);
  });

  testWidgets('a Reolink without them: only Picture and video', (tester) async {
    await show(tester, reolink(const CameraCapabilities(siren: true)));
    expect(row('card'), findsNothing);
    expect(row('sounds'), findsNothing);
    expect(row('display'), findsOneWidget);
    // Left out, said once.
    expect(row('missing'), findsOneWidget);
  });

  testWidgets('another brand: no picture and video settings of its own', (
    tester,
  ) async {
    await show(tester, onvifCamera);
    for (final k in ['card', 'sounds', 'display']) {
      expect(row(k), findsNothing, reason: k);
    }
  });

  testWidgets('an admin sees them; members see none', (tester) async {
    await show(tester, fullCamera, role: HubRole.admin);
    for (final k in ['card', 'sounds', 'display']) {
      expect(row(k), findsOneWidget, reason: k);
    }
    await tester.pumpWidget(const SizedBox());
    await show(tester, fullCamera, role: HubRole.member);
    for (final k in ['card', 'sounds', 'display']) {
      expect(row(k), findsNothing, reason: k);
    }
  });
}
