import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/light/presentation/cubit/light_settings_cubit.dart';
import 'package:camstead/features/light/presentation/screens/light_settings_screen.dart';
import 'package:camstead/features/ptz/presentation/cubit/ptz_settings_cubit.dart';
import 'package:camstead/features/ptz/presentation/screens/ptz_settings_screen.dart';
import 'package:camstead/features/ptz/presentation/widgets/preset_strip.dart';
import 'package:camstead/features/siren/presentation/cubit/siren_settings_cubit.dart';
import 'package:camstead/features/siren/presentation/screens/siren_settings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// The demo hub, with a guard that doesn't answer while [fail].
class _GuardFails extends FakeHubRepository {
  _GuardFails() : super(clock: testClock, bundle: DiskBundle());
  bool fail = true;

  @override
  Future<Result<PtzGuard>> ptzGuard(String cameraId) async => fail
      ? const Err(AppFailure(FailureKind.cameraOffline))
      : await super.ptzGuard(cameraId);
}

void phoneSized(WidgetTester tester) {
  tester.view
    ..physicalSize = const Size(1170, 2532)
    ..devicePixelRatio = 3;
  addTearDown(tester.view.reset);
}

void main() {
  testWidgets('a preset is renamed and deleted from Camera settings', (
    tester,
  ) async {
    phoneSized(tester);
    final hub = fakeHub();
    final cubit = PtzSettingsCubit(hub, DemoHub.livingId);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(value: cubit, child: const PtzSettingsView()),
      ),
    );
    await tester.pumpAndSettle();
    // The E1 Pro has no patrol: left out (said once at the end).
    expect(find.text('Patrol'), findsNothing);
    expect(find.byKey(const Key('ptz.tracking')), findsOneWidget);

    await tester.tap(find.byKey(const Key('ptz.preset.1')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('ptz.preset.rename')));
    await tester.pumpAndSettle();
    await tester.enterText(find.byKey(const Key('ptz.presetName')), ' Couch ');
    await tester.tap(find.byKey(const Key('ptz.presetName.save')));
    await tester.pumpAndSettle();
    expect(hub.controlWrites.last.$2, const PresetRequest('Couch'));
    expect(find.text('Couch'), findsOneWidget);

    await tester.tap(find.byKey(const Key('ptz.preset.0')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('ptz.preset.delete')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('ptz.preset.deleteConfirm')));
    await tester.pumpAndSettle();
    expect(hub.controlWrites.last.$2, 0);
    expect(find.byKey(const Key('ptz.preset.0')), findsNothing);
    await tester.scrollUntilVisible(
      find.byKey(const Key('ptz.missing')),
      300,
      scrollable: find.byType(Scrollable).first,
    );
    expect(find.byKey(const Key('ptz.missing')), findsOneWidget);
  });

  testWidgets("a section that didn't load says so, with Retry", (tester) async {
    phoneSized(tester);
    final hub = _GuardFails();
    final cubit = PtzSettingsCubit(hub, DemoHub.livingId);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(value: cubit, child: const PtzSettingsView()),
      ),
    );
    await tester.pumpAndSettle();
    // Not "not on this camera": it has one, it didn't answer.
    expect(find.byKey(const Key('ptz.failed')), findsOneWidget);
    expect(find.byKey(const Key('ptz.missing')), findsNothing);
    hub.fail = false;
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('ptz.failed')), findsNothing);
    expect(find.byKey(const Key('ptz.guard.enabled')), findsOneWidget);
  });

  testWidgets('the guard switch and calibration ask the hub', (tester) async {
    phoneSized(tester);
    final hub = fakeHub();
    final cubit = PtzSettingsCubit(hub, DemoHub.livingId);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(value: cubit, child: const PtzSettingsView()),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('ptz.guard.enabled')));
    await tester.pumpAndSettle();
    expect((hub.controlWrites.last.$2 as GuardPatch).enabled, isFalse);
    await tester.ensureVisible(find.byKey(const Key('ptz.calibrate')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('ptz.calibrate')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('ptz.calibrate.confirm')));
    await tester.pumpAndSettle();
    expect(hub.commands.last.$2, 'calibrate');
  });

  testWidgets('the live presets go there, and save the view', (tester) async {
    phoneSized(tester);
    final hub = fakeHub();
    final went = <Object>[];
    await tester.pumpWidget(
      themedApp(
        Scaffold(
          body: PresetStrip(
            hub: hub,
            cameraId: DemoHub.livingId,
            onPreset: went.add,
            onGuard: () => went.add('guard'),
            onEdit: () async => went.add('edit'),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('live.preset.2')));
    await tester.tap(find.byKey(const Key('live.preset.guard')));
    // Renaming and deleting: Pan and tilt, one tap away.
    await tester.tap(find.byKey(const Key('live.presets.edit')));
    await tester.pumpAndSettle();
    expect(went, [2, 'guard', 'edit']);
    await tester.tap(find.byKey(const Key('live.preset.add')));
    await tester.pumpAndSettle();
    await tester.enterText(find.byKey(const Key('ptz.presetName')), 'Hallway');
    await tester.tap(find.byKey(const Key('ptz.presetName.save')));
    await tester.pumpAndSettle();
    expect(hub.controlWrites.last.$2, const PresetRequest('Hallway'));
    expect(find.byKey(const Key('live.preset.3')), findsOneWidget);
  });

  testWidgets('a member goes to presets but saves none', (tester) async {
    phoneSized(tester);
    await tester.pumpWidget(
      themedApp(
        Scaffold(
          body: PresetStrip(
            hub: fakeHub(role: HubRole.member),
            cameraId: DemoHub.livingId,
            onPreset: (_) {},
            onEdit: () async {},
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('live.preset.0')), findsOneWidget);
    expect(find.byKey(const Key('live.preset.add')), findsNothing);
    expect(find.byKey(const Key('live.presets.edit')), findsNothing);
    expect(find.byKey(const Key('live.preset.guard')), findsNothing);
  });

  testWidgets('a detection schedule is painted and saved; nothing sounds', (
    tester,
  ) async {
    phoneSized(tester);
    final hub = fakeHub();
    final cubit = SirenSettingsCubit(hub, DemoHub.livingId);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(value: cubit, child: const SirenSettingsView()),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Never'), findsOneWidget);
    await tester.tap(find.byKey(const Key('siren.schedule.motion')));
    await tester.pumpAndSettle();
    // A stroke across the first hours of Sunday.
    final grid = tester.getRect(find.byKey(const Key('siren.week.grid')));
    await tester.dragFrom(
      grid.topLeft + const Offset(4, 4),
      Offset(grid.width / 4, 0),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('siren.week.save')));
    await tester.pumpAndSettle();
    final hours = cubit.state.settings!.scheduleOf(Detection.motion)!.hours;
    expect(hours.substring(0, 5), '11111');
    expect(hours.substring(24), '0' * (weekHours - 24));
    await tester.tap(find.byKey(const Key('siren.enabled')));
    await tester.pumpAndSettle();
    expect(cubit.state.settings!.enabled, isTrue);
    expect(hub.commands.where((c) => c.$2 is SirenRequest), isEmpty);
  });

  testWidgets('a floodlight mode is chosen and its hours shown', (
    tester,
  ) async {
    phoneSized(tester);
    final hub = fakeHub();
    final cubit = LightSettingsCubit(hub, DemoHub.yardId);
    addTearDown(cubit.close);
    await cubit.load();
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(value: cubit, child: const LightSettingsView()),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('light.duration')), findsOneWidget);
    expect(find.byKey(const Key('light.from')), findsNothing);
    await tester.tap(find.byKey(const Key('light.mode.schedule')));
    await tester.pumpAndSettle();
    expect(cubit.state.settings!.mode, LightMode.schedule);
    expect(find.byKey(const Key('light.from')), findsOneWidget);
    expect(find.byKey(const Key('light.duration')), findsNothing);
    expect(hub.controlWrites.single.$2, isA<LightSettingsPatch>());
  });

  testWidgets('cameras without them say so', (tester) async {
    phoneSized(tester);
    final light = LightSettingsCubit(fakeHub(), DemoHub.livingId);
    final siren = SirenSettingsCubit(fakeHub(), DemoHub.doorId);
    addTearDown(light.close);
    addTearDown(siren.close);
    await light.load();
    await siren.load();
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(value: light, child: const LightSettingsView()),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('light.unsupported')), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(
      themedApp(
        BlocProvider.value(value: siren, child: const SirenSettingsView()),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('siren.unsupported')), findsOneWidget);
  });
}
