import 'package:camstead/core/api/dto/camera_settings_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/settings/presentation/cubit/camera_controls_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/camera_controls_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

class LostResponseHub extends FakeHubRepository {
  LostResponseHub() : super(clock: testClock);
  int writes = 0;
  @override
  Future<Result<CameraSettings>> setCameraSetting(
    String id,
    String section,
    SettingPatch patch,
  ) async {
    writes++;
    await super.setCameraSetting(id, section, patch);
    return const Err(AppFailure(FailureKind.offline));
  }
}

void main() {
  test('stale edits reload without overwriting another device', () async {
    final hub = fakeHub();
    final cubit = CameraControlsCubit(hub, DemoHub.livingId, 'sounds');
    await cubit.load();
    final original = cubit.state.settings!.fields.first;
    await hub.setCameraSetting(
      DemoHub.livingId,
      'sounds',
      const SettingPatch(field: 'speakerVolume', value: 30, expected: 50),
    );
    await cubit.save(original, 60);
    expect(cubit.state.failure?.code, 'setting_changed');
    expect(cubit.state.settings!.fields.first.value, 30);
    expect(hub.commands.length, 1);
    await cubit.close();
    await hub.dispose();
  });
  test('lost write response is read back, never replayed', () async {
    final hub = LostResponseHub();
    final cubit = CameraControlsCubit(hub, DemoHub.livingId, 'sounds');
    await cubit.load();
    await cubit.save(cubit.state.settings!.fields.first, 60);
    expect(hub.writes, 1);
    expect(cubit.state.settings!.fields.first.value, 60);
    expect(cubit.state.failure?.kind, FailureKind.offline);
    await cubit.close();
    await hub.dispose();
  });
  test('invalid values and member writes are rejected', () async {
    final hub = fakeHub();
    final cubit = CameraControlsCubit(hub, DemoHub.livingId, 'sounds');
    await cubit.load();
    final volume = cubit.state.settings!.fields.first;
    for (final value in [101, -1, '50', null]) {
      await cubit.save(volume, value);
      expect(cubit.state.failure?.kind, FailureKind.invalidRequest);
    }
    expect(hub.commands, isEmpty);
    final member = FakeHubRepository(clock: testClock, role: HubRole.member);
    final result = await member.cameraSettings(DemoHub.livingId, 'sounds');
    expect(result.failureOrNull?.kind, FailureKind.forbidden);
    await cubit.close();
    await hub.dispose();
    await member.dispose();
  });
  testWidgets('camera controls edit and show readback', (tester) async {
    final hub = fakeHub();
    final cubit = CameraControlsCubit(hub, DemoHub.livingId, 'sounds');
    await cubit.load();
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(
          value: cubit,
          child: const CameraControlsView(section: 'sounds'),
        ),
      ),
    );
    await tester.tap(find.byKey(const Key('controls.recordAudio')));
    await tester.pumpAndSettle();
    expect(cubit.state.settings!.fields.last.value, isFalse);
    await tester.tap(find.byKey(const Key('controls.speakerVolume')));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.byKey(const Key('controls.edit.speakerVolume')),
      '45',
    );
    await tester.tap(find.byKey(const Key('controls.save')));
    await tester.pumpAndSettle();
    expect(cubit.state.settings!.fields.first.value, 45);
    await cubit.close();
    await hub.dispose();
  });
}
