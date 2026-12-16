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

/// Every camera settings row, in the order the page shows them.
const _all = [
  'name',
  'groups',
  'hubRecording',
  'cloud',
  'card',
  'detection',
  'masks',
  'ptz',
  'siren',
  'light',
  'onCamera',
  // The camera's own rules (ADR 0042).
  'cameraRules',
  // Camera administration and network (2026-10-17, ADR 0041).
  'users',
  'time',
  'firmware',
  'network',
  'restart',
  // Email and FTP close Advanced (few need them).
  'email',
  'ftp',
];

/// Camera settings in sections: rows for what the camera hasn't got are
/// hidden (one quiet line says so), rows that need a hub in Phone only or
/// that the hub does for the camera stay with their line; members read.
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
    // Tall enough for every row: lists build lazily (media and storage,
    // 2026-10-17: three rows more).
    tester.view
      ..physicalSize = const Size(1170, 9000)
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

  /// The rows on screen, top to bottom.
  List<String> rows(WidgetTester tester) {
    final shown = [
      for (final k in _all)
        if (find.byKey(Key('cameraSettings.$k')).evaluate().isNotEmpty) k,
    ];
    final y = {
      for (final k in shown)
        k: tester.getTopLeft(find.byKey(Key('cameraSettings.$k'))).dy,
    };
    return shown..sort((a, b) => y[a]!.compareTo(y[b]!));
  }

  Finder section(String id) => find.byKey(Key('cameraSettings.section.$id'));
  Finder subtitle(String row, String text) => find.descendant(
    of: find.byKey(Key('cameraSettings.$row')),
    matching: find.text(text),
  );

  group('with a hub', () {
    testWidgets('a camera with everything: every row, in sections', (
      tester,
    ) async {
      await show(tester, fullCamera);
      expect(rows(tester), _all);
      for (final s in [
        'camera',
        'recording',
        'detection',
        'controls',
        'advanced',
      ]) {
        expect(section(s), findsOneWidget, reason: s);
      }
      for (final header in [
        'Recording',
        'Detection and privacy',
        'Controls',
        'Advanced',
      ]) {
        expect(find.text(header), findsOneWidget, reason: header);
      }
      // The camera mails and uploads by itself.
      expect(subtitle('email', 'Sent by the camera'), findsOneWidget);
      expect(subtitle('cloud', 'Clips kept in Camstead cloud'), findsOneWidget);
      // Nothing left out, so nothing to say about it.
      expect(find.byKey(const Key('cameraSettings.missing')), findsNothing);
      expect(find.text('Not on this camera'), findsNothing);
      expect(find.byKey(const Key('cameraSettings.remove')), findsOneWidget);
    });

    testWidgets("a plain RTSP camera: what it hasn't got is hidden", (
      tester,
    ) async {
      await show(tester, rtspCamera);
      // The hub records it, here and to the cloud; nothing else applies
      // (no detections, so nothing for the hub to mail either).
      expect(rows(tester), ['name', 'groups', 'hubRecording', 'cloud']);
      // The hub's own zones stand in for the camera's (ADR 0112).
      for (final k in ['hubMotion', 'hubPrivacy']) {
        expect(find.byKey(Key('cameraSettings.$k')), findsOneWidget, reason: k);
      }
      for (final s in ['controls', 'advanced']) {
        expect(section(s), findsNothing, reason: s);
      }
      expect(find.text('Not on this camera'), findsNothing);
      // One quiet line instead.
      expect(find.byKey(const Key('cameraSettings.missing')), findsOneWidget);
      expect(find.text("Some settings aren't on this camera"), findsOneWidget);
    });

    testWidgets("the hub mails for a camera that can't, and says so", (
      tester,
    ) async {
      await show(tester, onvifCamera);
      expect(rows(tester), [
        'name',
        'groups',
        'hubRecording',
        'cloud',
        'ptz',
        'email',
      ]);
      expect(subtitle('email', 'Sent by your hub'), findsOneWidget);
    });

    testWidgets("an admin: the hub's mail is the owner's, said in its line", (
      tester,
    ) async {
      await show(tester, onvifCamera, role: HubRole.admin);
      expect(
        subtitle('email', 'Sent by your hub, set by the owner'),
        findsOneWidget,
      );
      // Not a way into a page that would only say so.
      await tester.tap(
        find.byKey(const Key('cameraSettings.email')),
        warnIfMissed: false,
      );
      await tester.pump();
      expect(find.byType(CameraSettingsView), findsOneWidget);
    });

    testWidgets('a camera that only turns has no Pan and tilt settings', (
      tester,
    ) async {
      const turns = Camera(
        id: DemoHub.livingId,
        name: 'Living Room',
        brand: 'onvif',
        host: '192.0.2.157',
        status: CameraStatus.online,
        capabilities: CameraCapabilities(
          ptz: PtzCapabilities(pan: true, tilt: true),
        ),
      );
      await show(tester, turns);
      expect(find.byKey(const Key('cameraSettings.ptz')), findsNothing);
      expect(find.byKey(const Key('cameraSettings.missing')), findsOneWidget);
    });

    testWidgets('no floodlight: only that row goes', (tester) async {
      const noLight = Camera(
        id: DemoHub.livingId,
        name: 'Living Room',
        brand: 'reolink',
        host: '192.0.2.157',
        status: CameraStatus.online,
        capabilities: CameraCapabilities(
          ptz: PtzCapabilities(pan: true, tilt: true, presets: true),
          siren: true,
          sdCard: true,
          detectionSettings: true,
          privacyMasks: true,
          cameraEmail: true,
          cameraFtp: true,
          admin: fullAdmin,
        ),
      );
      await show(tester, noLight);
      expect(
        rows(tester),
        [..._all]
          ..remove('light')
          ..remove('cameraRules'),
      );
      expect(find.byKey(const Key('cameraSettings.missing')), findsOneWidget);
    });

    testWidgets("an admin: everything but cloud recording (the owner's)", (
      tester,
    ) async {
      await show(tester, fullCamera, role: HubRole.admin);
      expect(rows(tester), [..._all]..remove('cloud'));
      // Cloud recording isn't the camera's to lack: no quiet line for it.
      expect(find.byKey(const Key('cameraSettings.missing')), findsNothing);
      expect(find.byKey(const Key('cameraSettings.remove')), findsOneWidget);
      expect(find.byKey(const Key('cameraSettings.readOnly')), findsNothing);
    });

    for (final role in [HubRole.member, HubRole.viewer, HubRole.guest]) {
      testWidgets('a ${role.name}: its name and groups, read only', (
        tester,
      ) async {
        await show(tester, fullCamera, role: role);
        expect(rows(tester), ['name', 'groups']);
        expect(
          find.byKey(const Key('cameraSettings.readOnly')),
          findsOneWidget,
        );
        expect(
          find.text('Only owners and admins change these'),
          findsOneWidget,
        );
        expect(find.byKey(const Key('cameraSettings.missing')), findsNothing);
        expect(find.byKey(const Key('cameraSettings.remove')), findsNothing);
        // Not tappable: nothing opens.
        await tester.tap(
          find.byKey(const Key('cameraSettings.name')),
          warnIfMissed: false,
        );
        await tester.pump();
        expect(find.byKey(const Key('camera.nameField')), findsNothing);
      });
    }
  });

  group('Phone only', () {
    setUp(registerPhoneOnly);

    testWidgets('what needs a hub stays and says so in a line', (tester) async {
      await show(tester, onvifCamera);
      expect(rows(tester), [
        'name',
        'groups',
        'hubRecording',
        'cloud',
        'ptz',
        'email',
      ]);
      expect(find.text('Record to this phone'), findsOneWidget);
      expect(
        subtitle('hubRecording', 'Records only while Camstead is open'),
        findsOneWidget,
      );
      expect(subtitle('cloud', 'Needs a hub at home'), findsOneWidget);
      expect(subtitle('email', 'Needs a hub at home'), findsOneWidget);
      expect(find.byKey(const Key('cameraSettings.missing')), findsOneWidget);

      // The needs-a-hub sheet says why, and how to get one.
      await tester.tap(find.byKey(const Key('cameraSettings.email')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('needsHub.why')), findsOneWidget);
      expect(find.byKey(const Key('needsHub.pair')), findsOneWidget);
    });

    testWidgets('cloud recording needs a hub: the sheet offers the card', (
      tester,
    ) async {
      const card = Camera(
        id: DemoHub.livingId,
        name: 'Living Room',
        brand: 'reolink',
        host: '192.0.2.157',
        status: CameraStatus.online,
        capabilities: CameraCapabilities(sdCard: true, cameraEmail: true),
      );
      await show(tester, card);
      expect(subtitle('cloud', 'Needs a hub at home'), findsOneWidget);
      // It mails by itself: no hub needed for that.
      expect(subtitle('email', 'Sent by the camera'), findsOneWidget);
      await tester.tap(find.byKey(const Key('cameraSettings.cloud')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('needsHub.card')), findsOneWidget);
    });

    testWidgets('a camera that uploads and mails by itself needs no hub', (
      tester,
    ) async {
      await show(tester, fullCamera);
      expect(rows(tester), _all);
      expect(find.text('Needs a hub at home'), findsNothing);
      expect(subtitle('cloud', 'Your camera uploads itself'), findsOneWidget);
      expect(subtitle('email', 'Sent by the camera'), findsOneWidget);
    });
  });
}
