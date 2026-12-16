import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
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

/// Ivideon through its cloud (ADR 0101): Add camera's sign-in, with its
/// line about RTSP.
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
  });
  tearDownAll(GetIt.I.reset);

  final catalog = demoCatalog();
  final preset = catalog.preset('ivideon')!;
  final state = AddCameraState(
    step: AddStep.signIn,
    catalog: catalog,
    catalogBrand: catalog.brandOf(preset.id),
    brandLabel: catalog.brandOf(preset.id)!.name,
    preset: preset,
  );

  screenGolden(
    'ivideon sign in',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 700),
      providers: [
        BlocProvider<AddCameraCubit>(create: (_) => _SeededAdd(state)),
      ],
      const AddCameraView(),
    ),
  );
}
