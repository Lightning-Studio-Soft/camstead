import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/core/hub/demo_vivint.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/cloud_sign_in_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/cloud_sign_in.dart';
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

/// Vivint (ADR 0072): Add camera's sign-in with Vivint's opt-in (off, and
/// refused while off), Vivint's code, and the sheet that signs a camera in
/// again.
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'vivint sign in again',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 560),
      providers: [
        BlocProvider<CloudSignInCubit>(
          create: (_) =>
              CloudSignInCubit(hub: fakeHub(), cameraId: DemoVivint.doorId),
        ),
      ],
      _sheet(
        (l) => l.cloudVideoSignInTitle('Vivint'),
        const CloudSignInBody(state: CloudSignInState(), maker: 'vivint'),
      ),
    ),
  );

  final catalog = demoCatalog();
  final preset = catalog.preset('vivint')!;
  AddCameraState at({
    AddStep step = AddStep.signIn,
    AppFailure? failure,
    String? sentTo,
  }) => AddCameraState(
    step: step,
    catalog: catalog,
    catalogBrand: catalog.brandOf(preset.id),
    brandLabel: 'Vivint',
    preset: preset,
    failure: failure,
    codeSentTo: sentTo,
  );

  for (final (name, state) in [
    ('vivint sign in', at()),
    (
      'vivint sign in off',
      at(
        failure: const AppFailure(
          FailureKind.invalidRequest,
          code: 'maker_cloud_off',
        ),
      ),
    ),
    ('vivint code', at(step: AddStep.code, sentTo: 'your phone or email')),
  ]) {
    screenGolden(
      name,
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        size: const Size(390, 800),
        providers: [
          BlocProvider<AddCameraCubit>(create: (_) => _SeededAdd(state)),
        ],
        const AddCameraView(),
      ),
    );
  }
}
