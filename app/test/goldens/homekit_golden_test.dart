import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/pairing/presentation/widgets/scanner_view.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _SeededAdd extends AddCameraCubit {
  _SeededAdd(AddCameraState s) : super(fakeHub()) {
    emit(s);
  }
}

/// HomeKit cameras (ADR 0062): Add camera's found list with HomeKit
/// cameras (one still in Apple Home), the setup code step from discovery
/// (and its errors), and from the brand list (with the address).
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    // Where the camera preview goes: no camera in tests.
    GetIt.I.registerSingleton<ScannerBuilder>(
      (context, onCode) => const ScannerUnavailable(),
    );
  });
  tearDownAll(GetIt.I.reset);

  final catalog = demoCatalog();
  final homekit = catalog.preset('homekit')!;
  const found = AddCameraState(
    step: AddStep.choose,
    devices: [
      DiscoveredDevice(
        host: '192.168.1.42',
        brand: 'homekit',
        name: 'Porch Cam',
        model: 'Eve Cam',
        added: false,
        deviceId: '0E:12:A7:C3:55:F0',
        paired: false,
      ),
      DiscoveredDevice(
        host: '192.168.1.43',
        brand: 'homekit',
        name: 'Front Door',
        model: 'Circle View Doorbell',
        added: false,
        deviceId: '7A:21:04:DD:90:1C',
        paired: true,
      ),
      DiscoveredDevice(
        host: '192.0.2.157',
        brand: 'reolink',
        name: 'Living Room',
        model: 'E1 Pro',
        added: true,
      ),
    ],
  );
  AddCameraState step({
    String? host = '192.168.1.42',
    bool inAppleHome = false,
    AppFailure? failure,
    bool fromList = false,
  }) => AddCameraState(
    step: AddStep.homekitCode,
    host: host,
    brand: 'homekit',
    suggestedName: host == null ? null : 'Porch Cam',
    deviceId: host == null ? null : '0E:12:A7:C3:55:F0',
    inAppleHome: inAppleHome,
    failure: failure,
    catalog: catalog,
    catalogBrand: fromList ? catalog.brandOf(homekit.id) : null,
    brandLabel: fromList ? 'HomeKit' : null,
    preset: fromList ? homekit : null,
  );

  for (final (name, state, height) in [
    ('homekit found', found, 760.0),
    ('homekit setup code', step(), 1000.0),
    (
      'homekit setup code wrong',
      step(
        failure: const AppFailure(
          FailureKind.cameraAuthFailed,
          code: 'camera_auth_failed',
        ),
      ),
      1000.0,
    ),
    (
      'homekit in apple home',
      step(
        host: '192.168.1.43',
        inAppleHome: true,
        failure: const AppFailure(
          FailureKind.unknown,
          code: 'already_paired',
          status: 409,
        ),
      ),
      1000.0,
    ),
    ('homekit by address', step(host: null, fromList: true), 1080.0),
  ]) {
    screenGolden(
      name,
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        size: Size(390, height),
        providers: [
          BlocProvider<AddCameraCubit>(create: (_) => _SeededAdd(state)),
        ],
        const AddCameraView(),
      ),
    );
  }
}
