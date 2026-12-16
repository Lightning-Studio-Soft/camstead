import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/core/hub/demo_verkada.dart';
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

/// Verkada (ADR 0073): Add camera's form for the organization's id and API
/// key (and a refused key), the first view's question with Verkada's
/// line, and the sheet that takes a new key.
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'verkada new key',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 560),
      providers: [
        BlocProvider<CloudSignInCubit>(
          create: (_) =>
              CloudSignInCubit(hub: fakeHub(), cameraId: DemoVerkada.lobbyId),
        ),
      ],
      _sheet(
        (l) => l.cloudVideoSignInTitle('Verkada'),
        const CloudSignInBody(state: CloudSignInState(), maker: 'verkada'),
      ),
    ),
  );

  screenGolden(
    'verkada first view',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 680),
      _sheet(
        (l) => l.cloudVideoTitle('Verkada'),
        const CloudVideoAsk(maker: 'verkada'),
      ),
    ),
  );

  final catalog = demoCatalog();
  final preset = catalog.preset('verkada')!;
  AddCameraState at({AppFailure? failure}) => AddCameraState(
    step: AddStep.signIn,
    catalog: catalog,
    catalogBrand: catalog.brandOf(preset.id),
    brandLabel: 'Verkada',
    preset: preset,
    failure: failure,
  );

  for (final (name, state) in [
    ('verkada sign in', at()),
    ('verkada key refused', at(failure: DemoVerkada.authFailed)),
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
