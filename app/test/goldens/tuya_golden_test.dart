import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/core/hub/demo_tuya.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/cloud_sign_in_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/cloud_sign_in.dart';
import 'package:camstead/features/live/presentation/widgets/cloud_video.dart';
import 'package:camstead/l10n/l10n.dart';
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

/// A sheet as it sits over a screen.
Widget _sheet(String Function(AppLocalizations l) title, Widget child) =>
    Builder(
      builder: (context) {
        final t = context.cs;
        return Scaffold(
          body: Container(
            color: t.colors.scrim.withValues(alpha: 0.45),
            alignment: Alignment.bottomCenter,
            child: Material(
              color: t.colors.surfaceRaised,
              shape: RoundedRectangleBorder(borderRadius: t.radii.sheetTopBr),
              child: Padding(
                padding: const EdgeInsets.only(top: CsSpace.s24),
                child: CsSheet(title: title(context.l10n), child: child),
              ),
            ),
          ),
        );
      },
    );

/// Tuya through its cloud (ADR 0067): Add camera's form for the owner's
/// own cloud project (and Tuya refusing it, and a project with no cameras
/// linked), the first-view question with its line about the project's
/// video service, and the sheet that takes the project's new Access Secret.
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'tuya cloud video sheet',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 680),
      _sheet(
        (l) => l.cloudVideoTitle('Tuya'),
        const CloudVideoAsk(maker: 'tuya'),
      ),
    ),
  );

  screenGolden(
    'tuya sign in again',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 560),
      providers: [
        BlocProvider<CloudSignInCubit>(
          create: (_) =>
              CloudSignInCubit(hub: fakeHub(), cameraId: DemoTuya.doorId),
        ),
      ],
      _sheet(
        (l) => l.cloudVideoSignInTitle('Tuya'),
        const CloudSignInBody(state: CloudSignInState(), maker: 'tuya'),
      ),
    ),
  );

  final catalog = demoCatalog();
  final preset = catalog.preset('tuya-cloud')!;
  AddCameraState at({AppFailure? failure}) => AddCameraState(
    step: AddStep.signIn,
    catalog: catalog,
    catalogBrand: catalog.brandOf(preset.id),
    brandLabel: 'Tuya',
    preset: preset,
    failure: failure,
  );

  for (final (name, state) in [
    ('tuya sign in', at()),
    ('tuya sign in refused', at(failure: DemoTuya.authFailed)),
    ('tuya no cameras', at(failure: DemoTuya.notInAccount)),
  ]) {
    screenGolden(
      name,
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        size: const Size(390, 760),
        providers: [
          BlocProvider<AddCameraCubit>(create: (_) => _SeededAdd(state)),
        ],
        const AddCameraView(),
      ),
    );
  }
}
