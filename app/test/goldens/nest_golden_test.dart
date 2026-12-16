import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/core/hub/demo_nest.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/oauth_sign_in.dart';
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

/// Google Nest through Google's SDM API (ADR 0064): Add camera's form for
/// the owner's own project and client (and a refused client), the consent
/// step (and a refused address), the first-view question, and the sheet
/// that signs a camera in again.
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'nest cloud video sheet',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 520),
      _sheet(
        (l) => l.cloudVideoTitle('Google'),
        const CloudVideoAsk(maker: 'nest'),
      ),
    ),
  );

  screenGolden(
    'nest sign in again',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 620),
      _sheet(
        (l) => l.cloudVideoSignInTitle('Google'),
        ConsentFields(
          url: DemoNest.consentUrl,
          keyPrefix: 'signIn',
          onSubmit: (_) {},
        ),
      ),
    ),
  );

  final catalog = demoCatalog();
  final nest = catalog.preset('nest')!;
  AddCameraState at(AddStep step, {AppFailure? failure}) => AddCameraState(
    step: step,
    catalog: catalog,
    catalogBrand: catalog.brandOf(nest.id),
    brandLabel: 'Google Nest',
    preset: nest,
    consentUrl: DemoNest.consentUrl,
    failure: failure,
  );

  for (final (name, state, height) in [
    ('nest sign in', at(AddStep.oauth), 860.0),
    (
      'nest sign in refused',
      at(
        AddStep.oauth,
        failure: const AppFailure(
          FailureKind.cameraAuthFailed,
          code: 'camera_auth_failed',
        ),
      ),
      860.0,
    ),
    ('nest consent', at(AddStep.consent), 760.0),
    (
      'nest consent wrong',
      at(
        AddStep.consent,
        failure: const AppFailure(
          FailureKind.unknown,
          code: 'maker_code_wrong',
          status: 409,
        ),
      ),
      760.0,
    ),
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
