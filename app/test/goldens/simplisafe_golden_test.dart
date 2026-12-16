import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/core/hub/demo_simplisafe.dart';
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

/// SimpliSafe through its cloud (ADR 0068): Add camera's email-only
/// sign-in, the step that sends SimpliSafe's page to a computer and takes
/// the address back (and a refused one), the first view's question with
/// its line about the plan, and the sheet that signs a camera in again.
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'simplisafe cloud video sheet',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 680),
      _sheet(
        (l) => l.cloudVideoTitle('SimpliSafe'),
        const CloudVideoAsk(maker: 'simplisafe'),
      ),
    ),
  );

  screenGolden(
    'simplisafe sign in again',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 680),
      _sheet(
        (l) => l.cloudVideoSignInTitle('SimpliSafe'),
        ConsentFields(
          url: DemoSimplisafe.consentUrl,
          maker: 'simplisafe',
          keyPrefix: 'signIn',
          onSubmit: (_) {},
        ),
      ),
    ),
  );

  final catalog = demoCatalog();
  final preset = catalog.preset('simplisafe')!;
  AddCameraState at(AddStep step, {AppFailure? failure}) => AddCameraState(
    step: step,
    catalog: catalog,
    catalogBrand: catalog.brandOf(preset.id),
    brandLabel: 'SimpliSafe',
    preset: preset,
    consentUrl: DemoSimplisafe.consentUrl,
    failure: failure,
  );

  for (final (name, state, height) in [
    ('simplisafe sign in', at(AddStep.signIn), 700.0),
    (
      'simplisafe sign in offline',
      at(
        AddStep.signIn,
        failure: const AppFailure(
          FailureKind.unknown,
          code: 'maker_cloud_down',
          status: 409,
        ),
      ),
      700.0,
    ),
    ('simplisafe consent', at(AddStep.consent), 820.0),
    (
      'simplisafe consent wrong',
      at(
        AddStep.consent,
        failure: const AppFailure(
          FailureKind.unknown,
          code: 'maker_code_wrong',
          status: 409,
        ),
      ),
      820.0,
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
