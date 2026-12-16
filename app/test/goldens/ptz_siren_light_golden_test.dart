import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/demo_ptz.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/light/presentation/cubit/light_settings_cubit.dart';
import 'package:camstead/features/light/presentation/screens/light_settings_screen.dart';
import 'package:camstead/features/ptz/presentation/cubit/presets_cubit.dart';
import 'package:camstead/features/ptz/presentation/cubit/ptz_settings_cubit.dart';
import 'package:camstead/features/ptz/presentation/screens/ptz_settings_screen.dart';
import 'package:camstead/features/ptz/presentation/widgets/preset_strip.dart';
import 'package:camstead/features/ptz/presentation/widgets/ptz_sheets.dart';
import 'package:camstead/features/siren/presentation/cubit/siren_settings_cubit.dart';
import 'package:camstead/features/siren/presentation/screens/siren_settings_screen.dart';
import 'package:camstead/features/siren/presentation/widgets/week_grid.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

import '../features/ptz/ptz_siren_light_cubits_test.dart' show withPatrol;
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _SeededPtz extends PtzSettingsCubit {
  _SeededPtz(HubRepository hub, PtzSettingsState s)
    : super(hub, DemoHub.livingId) {
    emit(s);
  }
}

class _SeededPresets extends PresetsCubit {
  _SeededPresets(HubRepository hub, PresetsState s)
    : super(hub, DemoHub.livingId) {
    emit(s);
  }
}

class _SeededSiren extends SirenSettingsCubit {
  _SeededSiren(HubRepository hub, SirenSettingsState s)
    : super(hub, DemoHub.livingId) {
    emit(s);
  }
}

class _SeededLight extends LightSettingsCubit {
  _SeededLight(HubRepository hub, LightSettingsState s)
    : super(hub, DemoHub.yardId) {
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

Widget _ptz(HubRepository hub, PtzSettingsState s) =>
    BlocProvider<PtzSettingsCubit>(
      create: (_) => _SeededPtz(hub, s),
      child: const PtzSettingsView(),
    );

Widget _siren(HubRepository hub, SirenSettingsState s) =>
    BlocProvider<SirenSettingsCubit>(
      create: (_) => _SeededSiren(hub, s),
      child: const SirenSettingsView(),
    );

Widget _light(HubRepository hub, LightSettingsState s) =>
    BlocProvider<LightSettingsCubit>(
      create: (_) => _SeededLight(hub, s),
      child: const LightSettingsView(),
    );

/// PTZ settings, the live view's presets, siren and light settings
/// (contracts/hub-api.md, 2026-10-17): every screen, a camera without the
/// feature, and the sheets.
void main() {
  final living = withPatrol().firstWhere((c) => c.id == DemoHub.livingId);
  const bare = Camera(
    id: 'onvif',
    name: 'Garage',
    brand: 'onvif',
    model: 'IPC',
    host: '192.168.1.80',
    status: CameraStatus.online,
    capabilities: CameraCapabilities(
      ptz: PtzCapabilities(pan: true, tilt: true),
      snapshot: true,
    ),
    streams: [],
    activity: {},
  );

  screenGolden(
    'ptz settings',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1900),
      _ptz(
        fakeHub(),
        PtzSettingsState(
          loading: false,
          camera: living,
          presets: demoPresets(DemoHub.livingId),
          guard: demoGuard(DemoHub.livingId),
          patrol: demoPatrol(DemoHub.livingId),
          tracking: true,
        ),
      ),
    ),
  );

  screenGolden(
    'ptz settings bare',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      _ptz(fakeHub(), const PtzSettingsState(loading: false, camera: bare)),
    ),
  );

  screenGolden(
    'ptz patrol sheet',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      Builder(
        builder: (context) => _sheet(
          context.l10n.ptzPatrolStops,
          PatrolForm(
            patrol: demoPatrol(DemoHub.livingId),
            presets: demoPresets(DemoHub.livingId).presets,
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'live presets',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 400),
      BlocProvider<PresetsCubit>(
        create: (_) => _SeededPresets(
          fakeHub(),
          PresetsState(loading: false, presets: demoPresets(DemoHub.livingId)),
        ),
        child: Scaffold(
          body: Padding(
            padding: const EdgeInsets.all(CsSpace.screen),
            child: PresetStripView(
              onPreset: (_) {},
              onGuard: () {},
              onEdit: () async {},
            ),
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'siren settings',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1300),
      _siren(
        fakeHub(),
        SirenSettingsState(loading: false, settings: demoSiren(DemoHub.yardId)),
      ),
    ),
  );

  screenGolden(
    'siren plays only',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      _siren(
        fakeHub(),
        const SirenSettingsState(
          loading: false,
          settings: SirenSettings(
            revision: 'r',
            plays: DetectionLevel(value: 3, min: 1, max: 10),
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'siren schedule',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 900),
      Builder(
        builder: (context) => _sheet(
          context.l10n.sirenScheduleTitle(context.l10n.kindPerson),
          WeekForm(initial: demoNights),
        ),
      ),
    ),
  );

  screenGolden(
    'light settings',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1200),
      _light(
        fakeHub(),
        LightSettingsState(loading: false, settings: demoLight(DemoHub.yardId)),
      ),
    ),
  );

  final scheduled = demoLight(DemoHub.yardId);
  screenGolden(
    'light schedule',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      _light(
        fakeHub(),
        LightSettingsState(
          loading: false,
          settings: LightSettings(
            revision: scheduled.revision,
            brightness: scheduled.brightness,
            mode: LightMode.schedule,
            modes: scheduled.modes,
            schedule: const LightWindow(start: '21:30', end: '05:00'),
            triggers: scheduled.triggers,
            duration: scheduled.duration,
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'light unsupported',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      _light(
        fakeHub(),
        const LightSettingsState(
          loading: false,
          failure: AppFailure(FailureKind.unsupported, code: 'unsupported'),
        ),
      ),
    ),
  );
}
