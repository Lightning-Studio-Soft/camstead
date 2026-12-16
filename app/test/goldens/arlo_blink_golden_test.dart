import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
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

/// A sheet as it sits over a screen (as in cloud_video_golden_test.dart).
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

/// Arlo and Blink through their clouds (ADR 0065, 0066): Add camera's
/// sign-in (Arlo's with the line about HomeKit and where the password is
/// kept; Blink's plain), and Blink's first-view sheet with its one line.
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
  });
  tearDownAll(GetIt.I.reset);

  final catalog = demoCatalog();
  AddCameraState signIn(String presetId, String label) {
    final preset = catalog.preset(presetId)!;
    return AddCameraState(
      step: AddStep.signIn,
      catalog: catalog,
      catalogBrand: catalog.brandOf(preset.id),
      brandLabel: label,
      preset: preset,
    );
  }

  // Blink's first view (ADR 0066): the sheet with its one line about
  // Blink's live view.
  screenGolden(
    'blink cloud video sheet',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 680),
      _sheet(
        (l) => l.cloudVideoTitle('Blink'),
        const CloudVideoAsk(maker: 'blink'),
      ),
    ),
  );

  screenGolden(
    'blink sign in',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 760),
      providers: [
        BlocProvider<AddCameraCubit>(
          create: (_) => _SeededAdd(signIn('blink', 'Blink')),
        ),
      ],
      const AddCameraView(),
    ),
  );

  screenGolden(
    'arlo sign in',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 760),
      providers: [
        BlocProvider<AddCameraCubit>(
          create: (_) => _SeededAdd(signIn('arlo', 'Arlo')),
        ),
      ],
      const AddCameraView(),
    ),
  );
}
