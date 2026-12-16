import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/camera_settings_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/demo_ptz.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/light/presentation/cubit/light_settings_cubit.dart';
import 'package:camstead/features/ptz/presentation/cubit/presets_cubit.dart';
import 'package:camstead/features/ptz/presentation/cubit/ptz_settings_cubit.dart';
import 'package:camstead/features/siren/presentation/cubit/siren_settings_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

/// A hub whose write answers are lost: the writes reached the camera.
class LostWriteHub extends FakeHubRepository {
  LostWriteHub() : super(clock: testClock, bundle: DiskBundle());
  int writes = 0;

  @override
  Future<Result<SirenSettings>> setSirenSettings(
    String cameraId,
    SirenPatch patch,
  ) async {
    writes++;
    await super.setSirenSettings(cameraId, patch);
    return const Err(AppFailure(FailureKind.offline));
  }

  @override
  Future<Result<PtzPreset>> savePtzPreset(String cameraId, String name) async {
    writes++;
    await super.savePtzPreset(cameraId, name);
    return const Err(AppFailure(FailureKind.offline));
  }
}

/// The demo living room with a patrol too (the E1 Pro has none).
List<Camera> withPatrol() => [
  for (final c in DemoHub.cameras(testNow))
    if (c.id == DemoHub.livingId)
      Camera(
        id: c.id,
        name: c.name,
        brand: c.brand,
        model: c.model,
        firmware: c.firmware,
        host: c.host,
        status: c.status,
        streams: c.streams,
        activity: c.activity,
        lastEventAt: c.lastEventAt,
        capabilities: CameraCapabilities(
          ptz: const PtzCapabilities(
            pan: true,
            tilt: true,
            presets: true,
            guard: true,
            patrol: true,
            tracking: true,
            calibrate: true,
          ),
          siren: true,
          snapshot: true,
          detections: c.capabilities.detections,
          sirenSettings: true,
        ),
      )
    else
      c,
];

FakeHubRepository patrolHub({HubRole role = HubRole.owner}) =>
    FakeHubRepository(
      clock: testClock,
      bundle: DiskBundle(),
      role: role,
      cameras: withPatrol(),
    );

void main() {
  group('PtzSettingsCubit', () {
    blocTest<PtzSettingsCubit, PtzSettingsState>(
      'loads what the camera has: presets, guard, tracking',
      build: () => PtzSettingsCubit(fakeHub(), DemoHub.livingId),
      act: (c) => c.load(),
      verify: (c) {
        final s = c.state;
        expect(s.loading, isFalse);
        expect(s.presets, demoPresets(DemoHub.livingId));
        expect(s.guard, demoGuard(DemoHub.livingId));
        // No patrol on the E1 Pro.
        expect(s.patrol, isNull);
        expect(s.caps?.patrol, isFalse);
        expect(s.tracking, isTrue);
      },
    );

    blocTest<PtzSettingsCubit, PtzSettingsState>(
      'a camera that cannot turn has no sections',
      build: () => PtzSettingsCubit(fakeHub(), DemoHub.doorId),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.caps, isNull);
        expect(c.state.presets, isNull);
      },
    );

    test('renames and deletes presets', () async {
      final hub = fakeHub();
      final c = PtzSettingsCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await c.load();
      await c.renamePreset(1, 'Couch');
      expect(
        c.state.presets!.presets[1],
        const PtzPreset(id: 1, name: 'Couch'),
      );
      expect(c.state.effect, PtzEffect.renamed);
      // A rename turns the camera to the preset first.
      expect(hub.commands.last.$2, const PtzRequest.preset(1));
      await c.deletePreset(0);
      expect(c.state.presets!.presets.map((p) => p.id), [1, 2]);
      expect(c.state.effect, PtzEffect.deleted);
    });

    test('the guard: on, its time, set here; a stale one reloads', () async {
      final hub = fakeHub();
      final c = PtzSettingsCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await c.load();
      await c.setGuardReturn(120);
      expect(c.state.guard!.returnAfter.value, 120);
      await c.setGuardEnabled(on: false);
      expect(c.state.guard!.enabled, isFalse);
      await c.setGuardHere();
      expect(hub.controlWrites.last.$2, isA<GuardPatch>());
      expect((hub.controlWrites.last.$2 as GuardPatch).setHere, isTrue);
      // Same value: nothing sent.
      final writes = hub.controlWrites.length;
      await c.setGuardReturn(120);
      expect(hub.controlWrites.length, writes);
      await c.goToGuard();
      expect(hub.commands.last.$2, const PtzRequest.guard());
    });

    test('patrol stops and running, tracking, calibration', () async {
      final hub = patrolHub();
      final c = PtzSettingsCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await c.load();
      expect(c.state.patrol, demoPatrol(DemoHub.livingId));
      const stops = [
        PatrolStop(preset: 1, dwellSeconds: 20, speed: 16),
        PatrolStop(preset: 2, dwellSeconds: 20, speed: 16),
      ];
      await c.setPatrolStops(stops);
      expect(c.state.patrol!.stops, stops);
      await c.setPatrolRunning(on: true);
      expect(c.state.patrol!.running, isTrue);
      await c.setTracking(on: false);
      expect(c.state.tracking, isFalse);
      final patch = hub.commands.whereType<(String, Object)>().last.$2;
      expect(patch, isA<SettingPatch>());
      await c.calibrate();
      expect(c.state.effect, PtzEffect.calibrating);
      expect(hub.commands.last.$2, 'calibrate');
    });

    test('an admin changes them; a member is refused by the hub', () async {
      final admin = PtzSettingsCubit(
        fakeHub(role: HubRole.admin),
        DemoHub.livingId,
      );
      addTearDown(admin.close);
      expect(admin.canEdit, isTrue);
      final member = PtzSettingsCubit(
        fakeHub(role: HubRole.member),
        DemoHub.livingId,
      );
      addTearDown(member.close);
      expect(member.canEdit, isFalse);
      await member.load();
      await member.setGuardEnabled(on: false);
      // Nothing was even sent.
      expect(member.state.busy, isFalse);
    });
  });

  group('PresetsCubit', () {
    blocTest<PresetsCubit, PresetsState>(
      'lists them for anyone who can turn the camera',
      build: () =>
          PresetsCubit(fakeHub(role: HubRole.member), DemoHub.livingId),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.presets!.presets.length, 3);
        expect(c.canSave, isFalse);
      },
    );

    blocTest<PresetsCubit, PresetsState>(
      'saves the current view as a new preset',
      build: () => PresetsCubit(fakeHub(), DemoHub.livingId),
      act: (c) async {
        await c.load();
        await c.save('Hallway');
      },
      verify: (c) {
        expect(
          c.state.presets!.presets.last,
          const PtzPreset(id: 3, name: 'Hallway'),
        );
        expect(c.state.effect, PresetsEffect.saved);
      },
    );

    test('a lost answer reloads instead of saving again', () async {
      final hub = LostWriteHub();
      final c = PresetsCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await c.load();
      await c.save('Hallway');
      expect(hub.writes, 1);
      expect(c.state.effect, PresetsEffect.failed);
      // The camera has it after all: the reload shows it.
      expect(c.state.presets!.presets.map((p) => p.name), contains('Hallway'));
    });

    blocTest<PresetsCubit, PresetsState>(
      'a camera without presets has none to show',
      build: () => PresetsCubit(fakeHub(), DemoHub.yardId),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.presets, isNull);
        expect(c.state.failure?.kind, FailureKind.unsupported);
      },
    );
  });

  group('SirenSettingsCubit', () {
    blocTest<SirenSettingsCubit, SirenSettingsState>(
      'loads the alarm switch, volume, schedule and plays',
      build: () => SirenSettingsCubit(fakeHub(), DemoHub.livingId),
      act: (c) => c.load(),
      verify: (c) {
        final s = c.state.settings!;
        expect(s.enabled, isFalse);
        expect(s.volume!.value, 90);
        expect(s.plays.value, 2);
        expect(s.scheduleOf(Detection.person)!.hours, demoNights);
      },
    );

    test('a write shows at once, then what the hub has', () async {
      final hub = fakeHub();
      final c = SirenSettingsCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await c.load();
      final states = <SirenSettingsState>[];
      final sub = c.stream.listen(states.add);
      await c.setVolume(70);
      await sub.cancel();
      expect(states.first.saving, isTrue);
      expect(states.first.view!.volume!.value, 70);
      expect(c.state.settings!.volume!.value, 70);
      expect(c.state.effect, SirenEffect.saved);
      await c.setPlays(5);
      await c.setSchedule(Detection.motion, demoAlways);
      await c.setEnabled(on: true);
      final s = c.state.settings!;
      expect((s.plays.value, s.enabled), (5, true));
      expect(s.scheduleOf(Detection.motion)!.always, isTrue);
      // Nothing sounded.
      expect(hub.commands.whereType<(String, SirenRequest)>(), isEmpty);
    });

    test('a lost answer reloads, never repeats', () async {
      final hub = LostWriteHub();
      final c = SirenSettingsCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await c.load();
      await c.setVolume(40);
      expect(hub.writes, 1);
      expect(c.state.effect, SirenEffect.failed);
      expect(c.state.settings!.volume!.value, 40);
    });

    blocTest<SirenSettingsCubit, SirenSettingsState>(
      'a camera without a siren says so',
      build: () => SirenSettingsCubit(fakeHub(), DemoHub.doorId),
      act: (c) => c.load(),
      verify: (c) => expect(c.state.unsupported, isTrue),
    );
  });

  group('LightSettingsCubit', () {
    blocTest<LightSettingsCubit, LightSettingsState>(
      'loads the floodlight',
      build: () => LightSettingsCubit(fakeHub(), DemoHub.yardId),
      act: (c) => c.load(),
      verify: (c) => expect(c.state.settings, demoLight(DemoHub.yardId)),
    );

    test('mode, schedule, triggers, duration, brightness', () async {
      final hub = fakeHub();
      final c = LightSettingsCubit(hub, DemoHub.yardId);
      addTearDown(c.close);
      await c.load();
      await c.setMode(LightMode.schedule);
      await c.setSchedule(const LightWindow(start: '21:00', end: '05:30'));
      await c.setTrigger(Detection.pet, on: true);
      await c.setDuration(300);
      await c.setBrightness(55);
      final s = c.state.settings!;
      expect(s.mode, LightMode.schedule);
      expect(s.schedule, const LightWindow(start: '21:00', end: '05:30'));
      expect(
        s.triggers.last,
        const LightTrigger(kind: Detection.pet, on: true),
      );
      expect((s.duration!.value, s.brightness!.value), (300, 55));
      expect(hub.controlWrites.length, 5);
      // An empty window and "other" are never sent.
      await c.setSchedule(const LightWindow(start: '05:30', end: '05:30'));
      await c.setMode(LightMode.other);
      expect(hub.controlWrites.length, 5);
    });

    blocTest<LightSettingsCubit, LightSettingsState>(
      'a camera without a floodlight says so',
      build: () => LightSettingsCubit(fakeHub(), DemoHub.livingId),
      act: (c) => c.load(),
      verify: (c) => expect(c.state.unsupported, isTrue),
    );
  });
}
