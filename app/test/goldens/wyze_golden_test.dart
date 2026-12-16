import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_catalog.dart';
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

/// Wyze through its cloud (ADR 0070): Add camera's sign-in with the
/// developer key under the account's password (and the note pointing to
/// the RTSP firmware's line), the key left empty, Wyze's code by text and
/// from an authenticator app, the first view's question with its line
/// about Wyze's plans, and the sheet that signs a camera in again.
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'wyze cloud video sheet',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 680),
      _sheet(
        (l) => l.cloudVideoTitle('Wyze'),
        const CloudVideoAsk(maker: 'wyze'),
      ),
    ),
  );

  screenGolden(
    'wyze sign in again',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 760),
      providers: [
        BlocProvider<CloudSignInCubit>(
          create: (_) => CloudSignInCubit(hub: fakeHub(), cameraId: 'cam'),
        ),
      ],
      _sheet(
        (l) => l.cloudVideoSignInTitle('Wyze'),
        const CloudSignInBody(state: CloudSignInState(), maker: 'wyze'),
      ),
    ),
  );

  final catalog = demoCatalog();
  final preset = catalog.preset('wyze-cloud')!;
  AddCameraState at(AddStep step, {AppFailure? failure, String? sentTo}) =>
      AddCameraState(
        step: step,
        catalog: catalog,
        catalogBrand: catalog.brandOf(preset.id),
        brandLabel: 'Wyze',
        preset: preset,
        codeSentTo: sentTo,
        failure: failure,
      );

  for (final (name, state, height) in [
    ('wyze sign in', at(AddStep.signIn), 900.0),
    (
      'wyze sign in no key',
      at(AddStep.signIn, failure: AddCameraCubit.noKey),
      900.0,
    ),
    ('wyze code', at(AddStep.code, sentTo: '***89'), 640.0),
    ('wyze code authenticator', at(AddStep.code, sentTo: ''), 640.0),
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
