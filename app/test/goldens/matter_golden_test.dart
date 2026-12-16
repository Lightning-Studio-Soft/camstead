import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/cameras/data/apple_matter.dart';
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
  _SeededAdd(AddCameraState s, {super.apple}) : super(fakeHub()) {
    emit(s);
  }
}

/// iOS's Matter step never opens Apple's sheet here.
class _NoSheet implements AppleMatter {
  const _NoSheet();

  @override
  Future<AppleMatterSupport> support() async => AppleMatterSupport.supported;

  @override
  Future<ApplePairing> pair(HubRepository hub) async => const AppleCancelled();
}

/// Matter cameras (ADR 0063): Add camera's setup-code step, as it opens
/// and after the camera refused the code; on iOS (ADR 0102), Apple's
/// sheet's step as it opens, below iOS 16.1, in Phone only (Matter needs a
/// hub there) and after the sheet stopped.
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
  });
  tearDownAll(GetIt.I.reset);

  final catalog = demoCatalog();
  final matter = catalog.preset('matter')!;
  AddCameraState at({AppFailure? failure, AppleMatterSupport? apple}) =>
      AddCameraState(
        step: AddStep.setupCode,
        catalog: catalog,
        catalogBrand: catalog.brandOf(matter.id),
        brandLabel: 'Matter',
        preset: matter,
        failure: failure,
        appleMatter: apple,
      );

  for (final (name, state, ios) in [
    ('matter setup code', at(), false),
    (
      'matter setup code refused',
      at(
        failure: const AppFailure(
          FailureKind.cameraAuthFailed,
          code: 'camera_auth_failed',
        ),
      ),
      false,
    ),
    ('matter apple', at(apple: AppleMatterSupport.supported), true),
    ('matter apple old ios', at(apple: AppleMatterSupport.oldIos), true),
    // Phone only on iPhone: no Matter in the hub inside the app.
    ('matter apple phone only', at(apple: AppleMatterSupport.needsHub), true),
    (
      'matter apple stopped',
      at(
        apple: AppleMatterSupport.supported,
        failure: const AppFailure(FailureKind.unknown, code: 'apple_failed'),
      ),
      true,
    ),
  ]) {
    screenGolden(
      name,
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        size: const Size(390, 760),
        providers: [
          BlocProvider<AddCameraCubit>(
            create: (_) =>
                _SeededAdd(state, apple: ios ? const _NoSheet() : null),
          ),
        ],
        const AddCameraView(),
      ),
    );
  }
}
