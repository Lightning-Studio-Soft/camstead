import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:camstead/features/cameras/domain/camera_summary.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_settings_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_summary_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/camera_settings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/camera_settings_fixtures.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// Camera settings in sections (2026-10-17): a camera with everything, a
/// plain RTSP camera (what it hasn't got is hidden), and Phone only (what
/// needs a hub says so).
void main() {
  Widget page(
    Camera camera, {
    required ThemeSpec spec,
    required double scale,
    Size size = const Size(390, 844),
  }) => phone(
    spec: spec,
    scale: scale,
    size: size,
    MultiBlocProvider(
      providers: [
        BlocProvider<CameraSettingsCubit>(
          create: (_) => SeededCameraSettings(camera),
        ),
        // The rows' values (finding 17).
        BlocProvider<CameraSummaryCubit>(create: (_) => _SeededSummary()),
      ],
      child: const CameraSettingsView(),
    ),
  );

  group('with a hub', () {
    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      await registerScreenDeps();
      await registerCloudEnv();
    });
    tearDown(GetIt.I.reset);

    screenGolden(
      'camera settings',
      (spec, scale) => page(
        fullCamera,
        spec: spec,
        scale: scale,
        size: const Size(390, 1300),
      ),
    );

    screenGolden(
      'camera settings rtsp',
      (spec, scale) => page(rtspCamera, spec: spec, scale: scale),
    );

    // Tablets and desktops (ADR 0108): a page of its own, centered.
    wideGolden(
      'camera settings',
      (w) => wide(
        spec: w.spec,
        scale: w.scale,
        size: w.size,
        MultiBlocProvider(
          providers: [
            BlocProvider<CameraSettingsCubit>(
              create: (_) => SeededCameraSettings(fullCamera),
            ),
            BlocProvider<CameraSummaryCubit>(create: (_) => _SeededSummary()),
          ],
          child: const CameraSettingsView(),
        ),
      ),
    );
  });

  group('Phone only', () {
    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      await registerScreenDeps();
      await registerCloudEnv();
      await registerPhoneOnly();
    });
    tearDown(GetIt.I.reset);

    screenGolden(
      'camera settings phone only',
      (spec, scale) => page(onvifCamera, spec: spec, scale: scale),
    );
  });
}

/// What the camera does, as the rows' values show it.
class _SeededSummary extends CameraSummaryCubit {
  _SeededSummary() : super(fakeHub()) {
    emit(
      const CameraSummary(
        kinds: [Detection.person, Detection.pet],
        sirenAuto: false,
        record: LocalRecord.events,
        sound: true,
      ),
    );
  }
}
