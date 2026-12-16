import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_detection.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/detection/presentation/cubit/detection_cubit.dart';
import 'package:camstead/features/detection/presentation/cubit/privacy_masks_cubit.dart';
import 'package:camstead/features/detection/presentation/cubit/zone_editor_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import '../../helpers/until.dart';

/// A hub whose write answer is lost: the write reached the camera.
class LostWriteHub extends FakeHubRepository {
  LostWriteHub() : super(clock: testClock, bundle: DiskBundle());
  int writes = 0;

  @override
  Future<Result<DetectionSettings>> setDetection(
    String cameraId,
    DetectionPatch patch,
  ) async {
    writes++;
    await super.setDetection(cameraId, patch);
    return const Err(AppFailure(FailureKind.offline));
  }

  @override
  Future<Result<PrivacyMasks>> setPrivacyMasks(
    String cameraId,
    PrivacyMasksPatch patch,
  ) async {
    writes++;
    await super.setPrivacyMasks(cameraId, patch);
    return const Err(AppFailure(FailureKind.offline));
  }
}

/// Loaded, with its picture: the picture arrives after the settings, and
/// a later state drops the one-shot effect.
Future<void> ready(DetectionCubit c) async {
  await c.load();
  await until(() => c.state.picture != null);
}

void main() {
  group('DetectionCubit', () {
    blocTest<DetectionCubit, DetectionState>(
      'loads the kinds, the camera and its picture',
      build: () => DetectionCubit(fakeHub(), DemoHub.livingId),
      act: (c) async {
        await c.load();
        // The picture comes after the settings.
        await until(() => c.state.picture != null);
      },
      verify: (c) {
        final s = c.state;
        expect(s.loading, isFalse);
        expect(s.settings!.types.map((t) => t.kind), [
          Detection.motion,
          Detection.person,
          Detection.pet,
        ]);
        expect(s.settings!.type(Detection.motion)!.enabled, isNull);
        expect(s.camera?.id, DemoHub.livingId);
        expect(s.aspect, closeTo(896 / 512, 1e-9));
        expect(s.picture, isNotNull);
      },
    );

    blocTest<DetectionCubit, DetectionState>(
      'a camera without detection settings says so',
      build: () => DetectionCubit(fakeHub(), DemoHub.doorId),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.unsupported, isTrue);
        expect(c.state.settings, isNull);
      },
    );

    test('a write shows at once, then what the camera has', () async {
      final hub = fakeHub();
      final c = DetectionCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await ready(c);
      final states = <DetectionState>[];
      final sub = c.stream.listen(states.add);
      await c.setSensitivity(Detection.person, 75);
      await sub.cancel();
      // Pending first: the slider stays where it was let go.
      expect(states.first.pending?.sensitivity, 75);
      expect(states.first.view(Detection.person)!.sensitivity!.value, 75);
      expect(c.state.pending, isNull);
      expect(c.state.effect, DetectionEffect.saved);
      final person = c.state.settings!.type(Detection.person)!;
      expect(person.sensitivity!.value, 75);
      expect(person.revision, isNot('demo-person-0'));
      expect(hub.detectionWrites, hasLength(1));
      expect(hub.detectionWrites.single.$2.zone, isNull, reason: 'only it');
    });

    test('nothing is sent when nothing changes', () async {
      final hub = fakeHub();
      final c = DetectionCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await ready(c);
      await c.setSensitivity(Detection.person, 60);
      await c.setEnabled(Detection.person, on: true);
      expect(hub.detectionWrites, isEmpty);
    });

    test('a change made elsewhere reloads instead of overwriting', () async {
      final hub = fakeHub();
      final c = DetectionCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await ready(c);
      final loaded = c.state.settings!.type(Detection.pet)!;
      // Another phone switches pets on meanwhile.
      await hub.setDetection(
        DemoHub.livingId,
        DetectionPatch(
          kind: Detection.pet,
          revision: loaded.revision,
          enabled: true,
        ),
      );
      await c.setSensitivity(Detection.pet, 20);
      expect(c.state.effect, DetectionEffect.changed);
      expect(c.state.failure?.code, 'setting_changed');
      final pet = c.state.settings!.type(Detection.pet)!;
      expect(pet.enabled, isTrue, reason: 'what the camera has now');
      expect(pet.sensitivity!.value, 60);
      expect(hub.detectionWrites, hasLength(1));
    });

    test('a lost answer is read back, never sent again', () async {
      final hub = LostWriteHub();
      final c = DetectionCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await ready(c);
      final zone = demoZone((col, row) => col < 45);
      await c.setZone(Detection.motion, zone.cells);
      expect(hub.writes, 1);
      expect(c.state.effect, DetectionEffect.failed);
      expect(c.state.failure?.kind, FailureKind.offline);
      expect(c.state.settings!.type(Detection.motion)!.zone, zone);
    });

    test('periods and object size go through the same checks', () async {
      final hub = fakeHub();
      final c = DetectionCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await ready(c);
      final motion = c.state.settings!.type(Detection.motion)!;
      final periods = [...motion.periods];
      periods[1] = periods[1].copyWith(enabled: true, sensitivity: 50);
      await c.setPeriods(Detection.motion, periods);
      expect(
        c.state.settings!.type(Detection.motion)!.periods[1].enabled,
        true,
      );
      await c.setTargetSize(
        Detection.person,
        const TargetSize(minWidth: 10, maxHeight: 90),
      );
      expect(
        c.state.settings!.type(Detection.person)!.targetSize,
        const TargetSize(minWidth: 10, maxHeight: 90),
      );
      // Out of range: the hub refuses, and the screen reloads.
      await c.setDelay(Detection.person, 9);
      expect(c.state.effect, DetectionEffect.failed);
      expect(c.state.failure?.kind, FailureKind.invalidRequest);
      expect(hub.detectionWrites, hasLength(2));
    });

    test('admins read, only the owner writes', () async {
      final hub = fakeHub(role: HubRole.admin);
      final c = DetectionCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await ready(c);
      expect(c.state.settings, isNotNull);
      expect(c.canEdit, isFalse);
      await c.setEnabled(Detection.pet, on: true);
      expect(c.state.pending, isNull);
      expect(hub.detectionWrites, isEmpty);
      final write = await hub.setDetection(
        DemoHub.livingId,
        const DetectionPatch(
          kind: Detection.pet,
          revision: 'demo-pet-0',
          enabled: true,
        ),
      );
      expect(write.failureOrNull?.kind, FailureKind.forbidden);
      final member = fakeHub(role: HubRole.member);
      final read = await member.detection(DemoHub.livingId);
      expect(read.failureOrNull?.kind, FailureKind.forbidden);
    });
  });

  group('ZoneEditorCubit', () {
    const zone = DetectionZone(cols: 10, rows: 4, cells: '');
    DetectionZone empty() => DetectionZone.filled(10, 4, on: false);

    blocTest<ZoneEditorCubit, ZoneEditorState>(
      'the brush paints the cells under it',
      build: () => ZoneEditorCubit(empty()),
      act: (c) => c.brush(2.5, 1.5, 1, 1),
      verify: (c) {
        final z = c.state.zone;
        expect(z.on(2, 1), isTrue);
        expect(z.on(1, 1) && z.on(3, 1) && z.on(2, 0) && z.on(2, 2), isTrue);
        expect(z.on(0, 1) || z.on(4, 1) || z.on(2, 3), isFalse);
        expect(c.state.dirty, isTrue);
      },
    );

    blocTest<ZoneEditorCubit, ZoneEditorState>(
      'a fast stroke leaves no gaps; Erase clears',
      build: () => ZoneEditorCubit(empty()),
      act: (c) => c
        ..stroke(0.5, 0.5, 9.5, 0.5, 0.5, 0.5)
        ..setErase(erase: true)
        ..brush(4.5, 0.5, 0.5, 0.5),
      verify: (c) {
        final z = c.state.zone;
        final row = [for (var col = 0; col < 10; col++) z.on(col, 0)];
        expect(row, [
          true,
          true,
          true,
          true,
          false,
          true,
          true,
          true,
          true,
          true,
        ]);
        expect(z.count, 9);
      },
    );

    blocTest<ZoneEditorCubit, ZoneEditorState>(
      'All and Clear; back to the start is not a change',
      build: () => ZoneEditorCubit(empty()),
      act: (c) {
        c.fill(on: true);
        expect(c.state.zone.whole, isTrue);
        c.fill(on: false);
      },
      verify: (c) {
        expect(c.state.zone.count, 0);
        expect(c.state.dirty, isFalse);
        expect(zone.cols, 10);
      },
    );

    test('a brush past the edge stays inside the grid', () {
      final c = ZoneEditorCubit(empty())..brush(-0.5, 3.9, 1.5, 1.5);
      expect(c.state.zone.on(0, 3), isTrue);
      expect(c.state.zone.cells.length, 40);
      addTearDown(c.close);
    });
  });

  group('PrivacyMasksCubit', () {
    blocTest<PrivacyMasksCubit, PrivacyMasksState>(
      'loads what the camera has',
      build: () => PrivacyMasksCubit(fakeHub(), DemoHub.livingId),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.enabled, isTrue);
        expect(c.state.areas, demoMasks(DemoHub.livingId).areas);
        expect(c.state.dirty, isFalse);
      },
    );

    test('add, move, resize and remove, kept inside the picture', () async {
      final c = PrivacyMasksCubit(fakeHub(), DemoHub.yardId);
      addTearDown(c.close);
      await c.load();
      expect(c.state.enabled, isFalse);
      c.add();
      expect(c.state.areas, hasLength(1));
      expect(c.state.selected, 0);
      expect(c.state.enabled, isTrue, reason: 'masks come on with an area');
      c.move(0, 0.9, -0.9);
      expect(c.state.areas.single.x, closeTo(0.7, 1e-9));
      expect(c.state.areas.single.y, 0);
      c.resize(0, MaskCorner.bottomLeft, -0.2, 0.1);
      final a = c.state.areas.single;
      expect(a.x, closeTo(0.5, 1e-9));
      expect(a.width, closeTo(0.5, 1e-9));
      expect(a.height, closeTo(0.4, 1e-9));
      // Never smaller than 5 % a side.
      c.resize(0, MaskCorner.topRight, -2, 2);
      expect(c.state.areas.single.width, closeTo(minMaskSide, 1e-9));
      expect(c.state.areas.single.height, closeTo(minMaskSide, 1e-9));
      for (var i = 0; i < 5; i++) {
        c.add();
      }
      expect(c.state.areas, hasLength(4), reason: 'the camera keeps 4');
      expect(c.state.full, isTrue);
      c
        ..select(2)
        ..remove();
      expect(c.state.areas, hasLength(3));
      expect(c.state.selected, isNull);
      expect(c.state.dirty, isTrue);
      c.discard();
      expect(c.state.areas, isEmpty);
      expect(c.state.dirty, isFalse);
    });

    test('saving sends the whole list once', () async {
      final hub = fakeHub();
      final c = PrivacyMasksCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await c.load();
      await until(() => c.state.picture != null);
      c
        ..add()
        ..setEnabled(on: false);
      await c.save();
      expect(c.state.effect, MasksEffect.saved);
      expect(c.state.masks!.areas, hasLength(2));
      expect(c.state.masks!.enabled, isFalse);
      expect(c.state.dirty, isFalse);
      expect(hub.maskWrites, hasLength(1));
      await c.save();
      expect(hub.maskWrites, hasLength(1), reason: 'nothing left to save');
    });

    test('after a save, the camera picture is taken again', () async {
      final hub = fakeHub();
      final c = PrivacyMasksCubit(
        hub,
        DemoHub.livingId,
        pictureAfterSave: const [Duration(milliseconds: 20)],
      );
      addTearDown(c.close);
      await c.load();
      await until(() => c.state.picture != null);
      final first = c.state.picture;
      expect(first, isNotNull);
      final seen = <PrivacyMasksState>[];
      final sub = c.stream.listen(seen.add);
      addTearDown(sub.cancel);
      c.add();
      await c.save();
      expect(c.state.effect, MasksEffect.saved);
      // Saved, said once; the picture on its way meanwhile.
      await until(
        () => seen.any(
          (s) => s.refreshingPicture && s.effect == MasksEffect.saved,
        ),
      );
      await until(() => !seen.last.refreshingPicture);
      expect(c.state.picture, isNotNull);
      expect(
        seen.map((s) => s.effectId).toSet(),
        hasLength(2),
        reason: 'one effect, not one per picture',
      );
    });

    test('a lost answer shows what the camera has', () async {
      final hub = LostWriteHub();
      final c = PrivacyMasksCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await c.load();
      await until(() => c.state.picture != null);
      c
        ..select(0)
        ..remove();
      await c.save();
      expect(hub.writes, 1);
      expect(c.state.effect, MasksEffect.failed);
      expect(c.state.areas, isEmpty, reason: 'the write did reach it');
      expect(c.state.dirty, isFalse);
    });

    test('admins see the masks and change nothing', () async {
      final hub = fakeHub(role: HubRole.admin);
      final c = PrivacyMasksCubit(hub, DemoHub.livingId);
      addTearDown(c.close);
      await c.load();
      c
        ..add()
        ..setEnabled(on: false)
        ..move(0, 0.1, 0.1);
      expect(c.state.dirty, isFalse);
      await c.save();
      expect(hub.maskWrites, isEmpty);
    });

    blocTest<PrivacyMasksCubit, PrivacyMasksState>(
      'a camera without masks says so',
      build: () => PrivacyMasksCubit(fakeHub(), DemoHub.doorId),
      act: (c) => c.load(),
      verify: (c) => expect(c.state.unsupported, isTrue),
    );
  });

  // ADR 0112: the same pages over the hub's own zones.
  group('on the hub', () {
    test('the motion page writes the hub zones, not the camera', () async {
      final hub = fakeHub();
      final c = DetectionCubit(hub, DemoHub.livingId, onHub: true);
      addTearDown(c.close);
      await ready(c);
      expect(c.state.settings!.types.map((t) => t.kind), ['motion']);
      expect(c.hubStatus, isNotNull);
      await c.setSensitivity('motion', 8);
      await c.setEnabled('motion', on: true);
      expect(hub.detectionWrites, isEmpty);
      expect(hub.hubZonesWrites, hasLength(2));
      final last = hub.hubZonesWrites.last.$2;
      expect(last.motion!.sensitivity, 8);
      expect(last.motion!.enabled, isTrue);
      expect(last.privacy, isNull);
      expect(c.state.settings!.type('motion')!.sensitivity!.value, 8);
    });

    test('the privacy page saves zones the camera then carries', () async {
      final hub = fakeHub();
      final c = PrivacyMasksCubit(hub, DemoHub.livingId, onHub: true);
      addTearDown(c.close);
      await c.load();
      c
        ..setEnabled(on: true)
        ..add();
      await c.save();
      expect(hub.maskWrites, isEmpty);
      expect(hub.hubZonesWrites.single.$2.privacy!.areas, hasLength(1));
      expect(hub.hubZonesWrites.single.$2.motion, isNull);
      final cams = await hub.cameras();
      final living = cams.valueOrNull!.firstWhere(
        (x) => x.id == DemoHub.livingId,
      );
      expect(living.privacyZones, hasLength(1));
    });
  });
}
