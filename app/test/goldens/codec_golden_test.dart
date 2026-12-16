import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_settings_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/camera_settings_screen.dart';
import 'package:camstead/features/ptz/presentation/cubit/ptz_settings_cubit.dart';
import 'package:camstead/features/ptz/presentation/screens/ptz_settings_screen.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../features/cameras/codec_switch_test.dart' show homeGuard;
import '../helpers/camera_settings_fixtures.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _SeededPtz extends PtzSettingsCubit {
  _SeededPtz(super.hub, super.cameraId, PtzSettingsState s) {
    emit(s);
  }
}

/// A sheet as it sits over a screen.
Widget _sheet(String title, Widget child) => Builder(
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
            child: CsSheet(title: title, scrollable: true, child: child),
          ),
        ),
      ),
    );
  },
);

/// The camera's video codec (2026-10-18, ADR 0051): Camera settings of an
/// ONVIF camera that sends H.265, the switch's confirmation, and PTZ
/// settings with a home position that never returns by itself.
void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
    await registerCloudEnv();
  });
  tearDown(GetIt.I.reset);

  Widget settings({required ThemeSpec spec, required double scale}) => phone(
    spec: spec,
    scale: scale,
    size: const Size(390, 1750),
    BlocProvider<CameraSettingsCubit>(
      create: (_) => SeededOnHub(CodecHub(), h265Camera),
      child: const CameraSettingsView(),
    ),
  );

  screenGolden(
    'camera settings h265',
    (spec, scale) => settings(spec: spec, scale: scale),
  );

  screenGolden(
    'codec switch confirm',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 600),
      Builder(
        builder: (context) {
          final l = context.l10n;
          return _sheet(
            l.codecSwitchTitle,
            CsConfirmBody(
              helper: l.codecSwitchHelper,
              confirmLabel: l.codecSwitch,
              cancelLabel: l.commonCancel,
              destructive: false,
            ),
          );
        },
      ),
    ),
  );

  screenGolden(
    'ptz settings home position',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 700),
      BlocProvider<PtzSettingsCubit>(
        create: (_) => _SeededPtz(
          CodecHub(),
          h265Camera.id,
          const PtzSettingsState(
            loading: false,
            camera: h265Camera,
            // ONVIF presets: numbered tokens, and hashed ones.
            presets: PtzPresets(
              presets: [
                PtzPreset(id: 1, name: 'Gate'),
                PtzPreset(id: 2316429701, name: 'Driveway'),
              ],
              maxPresets: 8,
            ),
            guard: homeGuard,
          ),
        ),
        child: const PtzSettingsView(),
      ),
    ),
  );
}
