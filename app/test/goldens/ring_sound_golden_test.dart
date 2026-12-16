import 'dart:io';

import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/push/ring_sound.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:camstead/features/alerts/presentation/cubit/alerts_cubit.dart';
import 'package:camstead/features/alerts/presentation/screens/alerts_screen.dart';
import 'package:camstead/features/settings/presentation/cubit/ring_sound_cubit.dart';
import 'package:camstead/features/settings/presentation/widgets/ring_sound_sheet.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart' show setUpAll, tearDownAll;
import 'package:get_it/get_it.dart';

import '../helpers/fake_ring_sound.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _Seeded extends RingSoundCubit {
  _Seeded(super._sounds, super._picker, RingSoundState s) {
    emit(s);
  }

  @override
  Future<void> load() async {}
}

class _SeededAlerts extends AlertsCubit {
  _SeededAlerts(super._hub, AlertsState s)
    : super(timeZone: const LocalTimeZone('Europe/Paris'), clock: testClock) {
    emit(s);
  }
}

const _chime = RingSound(
  name: 'Westminster chime',
  id: '0a1b2c3d',
  path: '/x/camstead-ring-0a1b2c3d.caf',
  file: 'camstead-ring-0a1b2c3d.caf',
);

/// Settings → Alerts → Ring sound (ADR 0119): Default, and a
/// picked file playing.
void main() {
  final sounds = RingSounds(
    store: RingSoundStore(MemorySecretStore()),
    platform: FakeRingSoundPlatform(Directory.systemTemp),
  );
  final picker = FakeSoundFilePicker();

  Widget sheet(ThemeSpec spec, double scale, RingSoundState s) => phone(
    spec: spec,
    scale: scale,
    size: const Size(390, 520),
    providers: [
      BlocProvider<RingSoundCubit>(create: (_) => _Seeded(sounds, picker, s)),
    ],
    Scaffold(
      body: Align(
        alignment: Alignment.bottomCenter,
        child: Builder(
          builder: (context) => Material(
            color: context.cs.colors.surface,
            child: CsSheet(
              title: context.l10n.settingsRingSound,
              scrollable: true,
              child: const RingSoundSheet(),
            ),
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'ring sound default',
    (spec, scale) => sheet(spec, scale, const RingSoundState(loading: false)),
  );

  screenGolden(
    'ring sound file',
    (spec, scale) => sheet(
      spec,
      scale,
      const RingSoundState(
        loading: false,
        sound: _chime,
        playing: RingPreview.custom,
      ),
    ),
  );

  // The row on Settings → Alerts, with a doorbell.
  setUpAll(() {
    GetIt.I
      ..registerSingleton<RingSounds>(sounds)
      ..registerFactory<RingSoundCubit>(
        () => _Seeded(
          sounds,
          picker,
          const RingSoundState(loading: false, sound: _chime),
        ),
      );
  });
  tearDownAll(() async {
    await GetIt.I.unregister<RingSoundCubit>();
    await GetIt.I.unregister<RingSounds>();
  });
  final hub = FakeHubRepository(clock: testClock, bundle: DiskBundle());
  screenGolden(
    'alerts ring sound',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 2300),
      providers: [
        BlocProvider<AlertsCubit>(
          create: (_) => _SeededAlerts(
            hub,
            AlertsState(
              now: testNow,
              loading: false,
              cameras: DemoHub.cameras(testNow),
            ),
          ),
        ),
      ],
      const AlertsView(),
    ),
  );
}
