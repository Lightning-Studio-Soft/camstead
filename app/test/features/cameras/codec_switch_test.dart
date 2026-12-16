import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/codec_dto.dart';
import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_settings_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/camera_settings_screen.dart';
import 'package:camstead/features/ptz/presentation/cubit/ptz_settings_cubit.dart';
import 'package:camstead/features/ptz/presentation/screens/ptz_settings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/camera_settings_fixtures.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// An ONVIF home position: set and gone to, never gone back to by itself
/// (contracts/fixtures/hub/ptz_guard_home.json; ADR 0051).
const homeGuard = PtzGuard(
  revision: 'home-1',
  enabled: false,
  set: true,
  returnAfter: DetectionLevel(value: 0, min: 0, max: 0),
);

class _SeededPtz extends PtzSettingsCubit {
  _SeededPtz(super.hub, super.cameraId, PtzSettingsState s) {
    emit(s);
  }
}

/// The camera's video codec (ADR 0051): the owner switches an H.265
/// camera to H.264 from Camera settings; a home-only guard has no return.
void main() {
  group('the cubit', () {
    late CodecHub hub;
    setUp(() => hub = CodecHub());

    blocTest<CameraSettingsCubit, CameraSettingsState>(
      'switches, then reads the camera again: H.264, no switch left',
      build: () => SeededOnHub(hub, h265Camera),
      act: (c) => c.switchToH264(),
      expect: () => [
        isA<CameraSettingsState>().having((s) => s.codecBusy, 'busy', true),
        isA<CameraSettingsState>()
            .having((s) => s.codecBusy, 'busy', false)
            .having((s) => s.codecSwitched, 'switched', true)
            .having((s) => s.offersCodecSwitch, 'offers', false),
        isA<CameraSettingsState>()
            .having((s) => s.camera?.capabilities.codecSwitch, 'cap', false)
            .having((s) => s.camera?.streams.first.codec, 'codec', 'h264'),
      ],
      verify: (_) => expect(hub.codecWrites, [('cam-h265', 'h264')]),
    );

    blocTest<CameraSettingsCubit, CameraSettingsState>(
      'a switch that fails leaves the row',
      build: () {
        hub.codecFailure = const AppFailure(
          FailureKind.cameraOffline,
          code: 'camera_offline',
          status: 409,
        );
        return SeededOnHub(hub, h265Camera);
      },
      act: (c) async {
        final failure = await c.switchToH264();
        expect(failure?.kind, FailureKind.cameraOffline);
      },
      expect: () => [
        isA<CameraSettingsState>().having((s) => s.codecBusy, 'busy', true),
        isA<CameraSettingsState>()
            .having((s) => s.codecBusy, 'busy', false)
            .having((s) => s.offersCodecSwitch, 'offers', true),
      ],
      verify: (_) => expect(hub.codecWrites, isEmpty),
    );

    test(
      'reads the encoders; only managers read, only the owner switches',
      () async {
        final codec = await hub.videoCodec('cam-h265');
        expect(codec.valueOrNull?.sendsH265, isTrue);
        expect(codec.valueOrNull?.canSwitch, isTrue);
        final admin = CodecHub(role: HubRole.admin);
        expect((await admin.videoCodec('cam-h265')).isOk, isTrue);
        expect(
          (await admin.setVideoCodec('cam-h265')).failureOrNull?.kind,
          FailureKind.forbidden,
        );
        final member = CodecHub(role: HubRole.member);
        expect(
          (await member.videoCodec('cam-h265')).failureOrNull?.kind,
          FailureKind.forbidden,
        );
        expect(
          (await hub.setVideoCodec(
            'cam-h265',
            codec: VideoCodecs.h265,
          )).failureOrNull?.kind,
          FailureKind.invalidRequest,
        );
        // A camera without the switch: unsupported.
        expect(
          (await fakeHub().videoCodec(fullCamera.id)).failureOrNull?.kind,
          FailureKind.unsupported,
        );
      },
    );
  });

  group('Camera settings', () {
    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      await registerScreenDeps();
      await registerCloudEnv();
    });
    tearDown(GetIt.I.reset);

    Future<void> show(
      WidgetTester tester,
      CameraSettingsCubit Function() cubit,
    ) async {
      tester.view
        ..physicalSize = const Size(1170, 6000)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        themedApp(
          BlocProvider<CameraSettingsCubit>(
            create: (_) => cubit(),
            child: const CameraSettingsView(),
          ),
        ),
      );
      await tester.pump();
    }

    const row = Key('cameraSettings.codec');
    const missing = Key('cameraSettings.missing');

    testWidgets('the owner sees it, confirms, and it goes', (tester) async {
      final hub = CodecHub();
      await show(tester, () => SeededOnHub(hub, h265Camera));
      expect(find.byKey(row), findsOneWidget);
      expect(find.text('Video format'), findsOneWidget);
      expect(find.text('This camera sends H.265'), findsOneWidget);
      // In Controls, after what the camera has there.
      expect(
        find.descendant(
          of: find.byKey(const Key('cameraSettings.section.controls')),
          matching: find.byKey(row),
        ),
        findsOneWidget,
      );
      // Cancel: nothing sent.
      await tester.tap(find.byKey(row));
      await tester.pumpAndSettle();
      expect(find.text('Switch to H.264?'), findsOneWidget);
      expect(find.text('Every device plays H.264.'), findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(hub.codecWrites, isEmpty);
      // Switch.
      await tester.tap(find.byKey(row));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('cameraSettings.codec.confirm')));
      await tester.pumpAndSettle();
      expect(hub.codecWrites, [('cam-h265', 'h264')]);
      expect(find.text('Now H.264'), findsOneWidget);
      expect(find.byKey(row), findsNothing);
      await tester.pump(const Duration(seconds: 5));
    });

    testWidgets('a failure says why and keeps the row', (tester) async {
      final hub = CodecHub()
        ..codecFailure = const AppFailure(
          FailureKind.cameraOffline,
          code: 'camera_offline',
          status: 409,
        );
      await show(tester, () => SeededOnHub(hub, h265Camera));
      await tester.tap(find.byKey(row));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('cameraSettings.codec.confirm')));
      await tester.pumpAndSettle();
      expect(find.byKey(row), findsOneWidget);
      expect(find.text('Now H.264'), findsNothing);
      await tester.pump(const Duration(seconds: 5));
    });

    testWidgets(
      'admins and cameras without it see no row, and none is missing',
      (tester) async {
        final admin = CodecHub(role: HubRole.admin);
        await show(tester, () => SeededOnHub(admin, h265Camera));
        expect(find.byKey(row), findsNothing);
        final asAdmin = find.byKey(missing).evaluate().length;

        final hub = CodecHub();
        const plain = Camera(
          id: 'cam-h265',
          name: 'Drive',
          brand: 'onvif',
          host: '192.168.1.64',
          status: CameraStatus.online,
          capabilities: CameraCapabilities(
            ptz: PtzCapabilities(
              pan: true,
              tilt: true,
              presets: true,
              guard: true,
            ),
            talk: true,
            snapshot: true,
            detections: [Detection.motion, Detection.person, Detection.vehicle],
          ),
        );
        await show(tester, () => SeededOnHub(hub, plain));
        expect(find.byKey(row), findsNothing);
        // The same footnote with or without it: never counted as missing.
        final without = find.byKey(missing).evaluate().length;
        await show(tester, () => SeededOnHub(hub, h265Camera));
        expect(find.byKey(missing).evaluate().length, without);
        expect(asAdmin, without);
      },
    );
  });

  group('a home position', () {
    testWidgets('has Set here and Go there, no return by itself', (
      tester,
    ) async {
      tester.view
        ..physicalSize = const Size(1170, 4000)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      final hub = CodecHub();
      await tester.pumpWidget(
        themedApp(
          BlocProvider<PtzSettingsCubit>(
            create: (_) => _SeededPtz(
              hub,
              h265Camera.id,
              const PtzSettingsState(
                loading: false,
                camera: h265Camera,
                guard: homeGuard,
              ),
            ),
            child: const PtzSettingsView(),
          ),
        ),
      );
      await tester.pump();
      expect(find.byKey(const Key('ptz.guard.setHere')), findsOneWidget);
      expect(find.byKey(const Key('ptz.guard.go')), findsOneWidget);
      expect(find.byKey(const Key('ptz.guard.enabled')), findsNothing);
      expect(find.byKey(const Key('ptz.guard.after')), findsNothing);
    });
  });
}
