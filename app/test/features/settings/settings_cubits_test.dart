import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/features/settings/presentation/cubit/camera_manage_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/hub_settings_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

void main() {
  group('HubSettingsCubit', () {
    blocTest<HubSettingsCubit, HubSettingsState>(
      'loads the hub and its paired phones',
      build: () => HubSettingsCubit(fakeHub()),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.loading, isFalse);
        expect(c.state.hub?.name, 'Home');
        expect(c.state.devices.map((d) => d.name), [
          'Pixel 9',
          "Sam's iPhone",
          "Mum's iPad",
          'Dog walker',
        ]);
        expect(c.state.groups.map((g) => g.name), ['Outside', 'Indoors']);
      },
    );

    test('renaming tells the session store and says so once', () async {
      final renamed = <String>[];
      final c = HubSettingsCubit(
        fakeHub(),
        onRenamed: (id, name) => renamed.add(name),
      );
      await c.load();
      await c.rename('  Casa ');
      expect(c.state.hub?.name, 'Casa');
      expect(renamed, ['Casa']);
      expect(c.state.effect, HubSettingsEffect.renamed);
      await c.rename('Casa');
      expect(renamed, hasLength(1), reason: 'unchanged names are not sent');
      await c.close();
    });

    blocTest<HubSettingsCubit, HubSettingsState>(
      'removing a phone',
      build: () => HubSettingsCubit(fakeHub()),
      act: (c) async {
        await c.load();
        await c.removeDevice(c.state.devices.last.id);
      },
      verify: (c) {
        expect(c.state.devices, hasLength(3));
        expect(c.state.effect, HubSettingsEffect.deviceRemoved);
      },
    );
  });

  group('CameraManageCubit', () {
    blocTest<CameraManageCubit, CameraManageState>(
      'rename and remove',
      build: () => CameraManageCubit(fakeHub()),
      act: (c) async {
        await c.load();
        await c.rename(DemoHub.yardId, 'Garden');
        await c.remove(DemoHub.garageId);
      },
      verify: (c) {
        expect(c.state.cameras.map((x) => x.name), [
          'Living Room',
          'Front Door',
          'Garden',
        ]);
        expect(c.state.effect, CameraManageEffect.removed);
      },
    );

    blocTest<CameraManageCubit, CameraManageState>(
      'empty names are ignored',
      build: () => CameraManageCubit(fakeHub()),
      act: (c) async {
        await c.load();
        await c.rename(DemoHub.yardId, '   ');
      },
      verify: (c) => expect(c.state.cameras[2].name, 'Backyard'),
    );
  });
}
