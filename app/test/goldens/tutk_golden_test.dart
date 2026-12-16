import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_settings_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/camera_settings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/camera_settings_fixtures.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// A Wyze camera at home over TUTK (ADR 0082): its settings, where the
/// switch for video through Wyze is only for when it can't be reached at
/// home.
void main() {
  const camera = Camera(
    id: DemoHub.wyzeHomeId,
    name: 'Front Porch',
    brand: 'wyze',
    model: 'Cam v3',
    host: 'wyze-c8cd3c642730',
    status: CameraStatus.online,
    capabilities: DemoHub.wyzeHome,
    streams: [
      StreamInfo(
        id: 'main',
        codec: 'h264',
        width: 1920,
        height: 1080,
        fps: 20,
        bitrateKbps: 0,
      ),
      StreamInfo(
        id: 'sub',
        codec: 'h264',
        width: 640,
        height: 360,
        fps: 20,
        bitrateKbps: 0,
      ),
    ],
    activity: {'motion': false, 'person': false},
    cloudVideo: CloudVideo.ask,
  );

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'tutk wyze settings',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 700),
      BlocProvider<CameraSettingsCubit>(
        create: (_) => SeededCameraSettings(camera),
        child: const CameraSettingsView(),
      ),
    ),
  );
}
