import 'dart:convert';
import 'dart:io';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/api/dto/media_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/demo_media.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/sounds/presentation/cubit/sounds_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

/// A hub whose sounds answers are lost: the write reached the camera.
class LostSoundsHub extends FakeHubRepository {
  LostSoundsHub() : super(clock: testClock, bundle: DiskBundle());
  int writes = 0;

  @override
  Future<Result<CameraSounds>> setCameraSounds(
    String cameraId,
    SoundsPatch patch,
  ) async {
    writes++;
    await super.setCameraSounds(cameraId, patch);
    return const Err(AppFailure(FailureKind.offline));
  }
}

/// A doorbell behind a Home Hub, with every sound (the contract's
/// fixture).
CameraSounds fullSounds() => CameraSounds.fromJson(
  asJson(
    jsonDecode(
      File('../contracts/fixtures/media/camera_sounds.json').readAsStringSync(),
    ),
  ),
);

void main() {
  const door = DemoHub.doorId;
  const living = DemoHub.livingId;

  group('SoundsCubit', () {
    blocTest<SoundsCubit, SoundsState>(
      'loads the volumes, the button sound and the chimes',
      build: () => SoundsCubit(fakeHub(), door),
      act: (c) => c.load(),
      expect: () => [SoundsState(loading: false, sounds: demoSounds(door))],
      verify: (c) {
        final s = c.state.view!;
        expect(s.volumes.map((v) => v.kind), ['speaker', 'talk', 'doorbell']);
        expect(s.doorbellButton, isTrue);
        expect(s.chimes.map((x) => (x.name, x.online)), [
          ('Hall', true),
          ('Kitchen', false),
        ]);
      },
    );

    late FakeHubRepository hub;
    blocTest<SoundsCubit, SoundsState>(
      'a volume: only that level, pending until the hub answers',
      build: () {
        hub = fakeHub();
        return SoundsCubit(hub, living);
      },
      act: (c) async {
        await c.load();
        await c.setVolume(VolumeKind.talk, 40);
      },
      skip: 1,
      expect: () => [
        isA<SoundsState>()
            .having((s) => s.saving, 'saving', isTrue)
            .having((s) => s.view?.volumeOf('talk')?.level.value, 'shown', 40),
        isA<SoundsState>()
            .having((s) => s.saving, 'saving', isFalse)
            .having((s) => s.effect, 'effect', SoundsEffect.saved)
            .having(
              (s) => s.sounds?.volumeOf('talk')?.level.value,
              'read back',
              40,
            ),
      ],
      verify: (c) {
        final patch = hub.mediaWrites.single.$2 as SoundsPatch;
        expect(patch.toJson(), {
          'revision': 'demo-sounds',
          'volumes': {'talk': 40},
        });
        // The speaker stays.
        expect(c.state.sounds!.volumeOf('speaker')!.level.value, 90);
      },
    );

    test('the same level, or one out of range, sends nothing', () async {
      final hub = fakeHub();
      final c = SoundsCubit(hub, living);
      addTearDown(c.close);
      await c.load();
      await c.setVolume(VolumeKind.speaker, 90);
      await c.setVolume(VolumeKind.speaker, 101);
      await c.setVolume(VolumeKind.doorbell, 10);
      expect(hub.mediaWrites, isEmpty);
    });

    test("a Home Hub's tune: the event and its tune only", () async {
      final hub = fakeHub()..putSounds(door, fullSounds());
      final c = SoundsCubit(hub, door);
      addTearDown(c.close);
      await c.load();
      await c.setTune('visitor', 'goodday');
      expect((hub.mediaWrites.single.$2 as SoundsPatch).toJson(), {
        'revision': '3be8b1b48b7b0b50',
        'tunes': [
          {'event': 'visitor', 'tune': 'goodday'},
        ],
      });
      expect(c.state.sounds!.tunes, const [
        EventTune(event: 'alarm', tune: 'alarm'),
        EventTune(event: 'visitor', tune: 'goodday'),
      ]);
      // An event the hub doesn't play for, or a tune it hasn't got.
      await c.setTune('motion', 'loop');
      await c.setTune('alarm', 'kazoo');
      expect(hub.mediaWrites, hasLength(1));
    });

    test('the demo doorbell has no Home Hub: no tunes', () async {
      final c = SoundsCubit(fakeHub(), door);
      addTearDown(c.close);
      await c.load();
      expect(c.state.sounds!.tunes, isEmpty);
    });

    test('a chime: its volume, light and a tune; never alarm', () async {
      final hub = fakeHub();
      final c = SoundsCubit(hub, door);
      addTearDown(c.close);
      await c.load();
      await c.setChimeVolume(3, 2);
      await c.setChimeLed(3, on: false);
      await c.setChimeTune(3, 'motion', 'loop');
      await c.setChimeTune(3, 'visitor', null);
      // A chime never plays the siren's sound.
      await c.setChimeTune(3, 'person', Tunes.alarm);
      final hall = c.state.sounds!.chime(3)!;
      expect(hall.volume!.value, 2);
      expect(hall.led, isFalse);
      expect(hall.tunes.map((t) => (t.kind, t.tune)), [
        ('visitor', null),
        ('motion', 'loop'),
        ('person', 'moonlight'),
      ]);
      expect(hub.mediaWrites, hasLength(4));
      expect((hub.mediaWrites.last.$2 as SoundsPatch).toJson()['chimes'], [
        {
          'id': 3,
          'tunes': [
            {'kind': 'visitor', 'tune': null},
          ],
        },
      ]);
    });

    test('an offline chime is shown, not changed', () async {
      final hub = fakeHub();
      final c = SoundsCubit(hub, door);
      addTearDown(c.close);
      await c.load();
      await c.setChimeLed(5, on: true);
      await c.setChimeVolume(5, 1);
      expect(hub.mediaWrites, isEmpty);
    });

    test('a lost answer reloads, and is never sent again', () async {
      final hub = LostSoundsHub();
      final c = SoundsCubit(hub, door);
      addTearDown(c.close);
      await c.load();
      await c.setDoorbellButton(on: false);
      expect(hub.writes, 1);
      expect(c.state.effect, SoundsEffect.failed);
      expect(c.state.failure?.kind, FailureKind.offline);
      // What the camera took, read back.
      expect(c.state.sounds!.doorbellButton, isFalse);
      expect(c.state.saving, isFalse);
    });

    test('a stale revision says it changed elsewhere', () async {
      final hub = fakeHub();
      final c = SoundsCubit(hub, living);
      addTearDown(c.close);
      await c.load();
      // Another phone changes it first.
      await hub.setCameraSounds(
        living,
        const SoundsPatch(revision: 'demo-sounds', volumes: {'speaker': 20}),
      );
      await c.setVolume(VolumeKind.talk, 30);
      expect(c.state.effect, SoundsEffect.changed);
      expect(c.state.sounds!.volumeOf('speaker')!.level.value, 20);
      expect(c.state.sounds!.volumeOf('talk')!.level.value, 80);
    });

    test('members never reach it; admins change it', () async {
      final member = SoundsCubit(fakeHub(role: HubRole.member), living);
      addTearDown(member.close);
      await member.load();
      expect(member.state.failure?.kind, FailureKind.forbidden);
      final hub = fakeHub(role: HubRole.admin);
      final admin = SoundsCubit(hub, living);
      addTearDown(admin.close);
      await admin.load();
      await admin.setVolume(VolumeKind.speaker, 50);
      expect(hub.mediaWrites, hasLength(1));
    });
  });
}
