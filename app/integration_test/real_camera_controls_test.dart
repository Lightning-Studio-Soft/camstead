import 'package:camstead/core/api/dto/camera_settings_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:camstead/features/settings/presentation/cubit/camera_controls_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/camera_controls_screen.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Fresh QA hub containing a copy of the camera configuration. This test
/// changes only the status light and restores it. Never siren/privacy/reset.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  testWidgets('camera settings load and a light edit reaches the camera', (
    tester,
  ) async {
    await launchApp(tester);
    final sessions = GetIt.I<HubSessions>();
    final previous = sessions.active?.hubId;
    final paired = await GetIt.I<PairingRepository>().pair(
      PairLink.parse(const String.fromEnvironment('PAIR_URI')),
    );
    expect(paired.isOk, isTrue);
    final hub = sessions.require;
    expect(hub.role, HubRole.owner);
    final router = GetIt.I<GoRouter>();
    final cameras = (await hub.cameras()).valueOrNull!;
    final id = cameras.first.id;
    CameraSetting? before;
    try {
      for (final section in cameraSettingsSections) {
        router.go(SettingsPaths.cameraSection(id, section));
        await waitFor(tester, find.byType(CameraControlsView));
        final cubit = tester
            .element(find.byType(CameraControlsView))
            .read<CameraControlsCubit>();
        for (var i = 0; i < 80 && cubit.state.loading; i++) {
          await pumpFor(tester, const Duration(milliseconds: 150));
        }
        expect(cubit.state.failure, isNull, reason: section);
        expect(cubit.state.settings?.section, section);
        expect(cubit.state.settings!.fields, isNotEmpty, reason: section);
        debugPrint(
          'CAMSTEAD_RESULT settings $section: ${cubit.state.settings!.fields.length} fields',
        );
      }
      router.go(SettingsPaths.cameraSection(id, 'lights'));
      await waitFor(tester, find.byKey(const Key('controls.statusLight')));
      final cubit = tester
          .element(find.byType(CameraControlsView))
          .read<CameraControlsCubit>();
      before = cubit.state.settings!.fields.firstWhere(
        (f) => f.id == 'statusLight',
      );
      final next = before.value == 'On' ? 'Off' : 'On';
      await tester.tap(find.byKey(const Key('controls.statusLight')));
      await waitFor(tester, find.byKey(Key('controls.option.$next')));
      await pumpFor(tester, const Duration(milliseconds: 500));
      await tester.tap(find.byKey(Key('controls.option.$next')));
      for (var i = 0; i < 80; i++) {
        await pumpFor(tester, const Duration(milliseconds: 150));
        if (!cubit.state.saving &&
            cubit.state.settings!.fields.any(
              (f) => f.id == 'statusLight' && f.value == next,
            )) {
          break;
        }
      }
      expect(cubit.state.failure, isNull);
      expect(
        cubit.state.settings!.fields
            .firstWhere((f) => f.id == 'statusLight')
            .value,
        next,
      );
      debugPrint(
        'CAMSTEAD_RESULT status light: phone edit read back from camera',
      );
    } finally {
      if (before != null) {
        final current = await hub.cameraSettings(id, 'lights');
        final value = current.valueOrNull!.fields
            .firstWhere((f) => f.id == 'statusLight')
            .value;
        final restored = await hub.setCameraSetting(
          id,
          'lights',
          SettingPatch(
            field: 'statusLight',
            value: before.value,
            expected: value,
          ),
        );
        expect(restored.isOk, isTrue);
        debugPrint('CAMSTEAD_RESULT status light: restored');
      }
      await sessions.forget(hub.hubId);
      if (previous != null) await sessions.switchTo(previous);
      router.go(AppRoutes.cameras);
    }
  });
}
