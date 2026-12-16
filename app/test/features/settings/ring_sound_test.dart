import 'dart:io';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/push/ring_sound.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/settings/presentation/cubit/ring_sound_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fake_ring_sound.dart';

/// Settings → Alerts → Ring sound (ADR 0119).
void main() {
  late Directory dir;
  late FakeRingSoundPlatform platform;
  late FakeSoundFilePicker picker;
  late RingSounds sounds;

  setUp(() {
    dir = Directory.systemTemp.createTempSync('ring_sound_cubit');
    platform = FakeRingSoundPlatform(dir);
    picker = FakeSoundFilePicker((name: 'Chime.mp3', path: '/tmp/c.mp3'));
    sounds = RingSounds(
      store: RingSoundStore(MemorySecretStore()),
      platform: platform,
    );
  });
  tearDown(() => dir.deleteSync(recursive: true));

  RingSoundCubit build() => RingSoundCubit(sounds, picker);

  blocTest<RingSoundCubit, RingSoundState>(
    'loads Default',
    build: build,
    act: (c) => c.load(),
    expect: () => [const RingSoundState(loading: false)],
  );

  blocTest<RingSoundCubit, RingSoundState>(
    'a picked file becomes the sound',
    build: build,
    act: (c) async {
      await c.load();
      await c.choose();
    },
    skip: 1,
    expect: () => [
      const RingSoundState(loading: false, busy: true),
      isA<RingSoundState>()
          .having((s) => s.busy, 'busy', false)
          .having((s) => s.sound?.name, 'name', 'Chime')
          .having((s) => s.effect, 'effect', isNull),
    ],
  );

  blocTest<RingSoundCubit, RingSoundState>(
    'a long file is trimmed, and the sheet says so once',
    build: build,
    setUp: () => platform.trimmed = true,
    act: (c) async {
      await c.load();
      await c.choose();
    },
    verify: (c) {
      expect(c.state.sound?.name, 'Chime');
      expect(c.state.effect, RingSoundEffect.trimmed);
      expect(c.state.effectId, 1);
    },
  );

  blocTest<RingSoundCubit, RingSoundState>(
    'a file that is no sound is refused; Default stays',
    build: build,
    setUp: () => platform.refuse = const RingSoundUnsupported(),
    act: (c) async {
      await c.load();
      await c.choose();
    },
    verify: (c) {
      expect(c.state.sound, isNull);
      expect(c.state.busy, isFalse);
      expect(c.state.effect, RingSoundEffect.unsupported);
    },
  );

  blocTest<RingSoundCubit, RingSoundState>(
    'closing the picker changes nothing',
    build: build,
    setUp: () => picker.file = null,
    act: (c) async {
      await c.load();
      await c.choose();
    },
    skip: 1,
    expect: () => <RingSoundState>[],
    verify: (_) => expect(picker.picks, 1),
  );

  blocTest<RingSoundCubit, RingSoundState>(
    'a picker that fails says so',
    build: build,
    setUp: () => picker.error = Exception('no picker'),
    act: (c) async {
      await c.load();
      await c.choose();
    },
    verify: (c) => expect(c.state.effect, RingSoundEffect.failed),
  );

  blocTest<RingSoundCubit, RingSoundState>(
    'Default again',
    build: build,
    act: (c) async {
      await c.load();
      await c.choose();
      await c.useDefault();
    },
    verify: (c) async {
      expect(c.state.sound, isNull);
      expect(await sounds.current(), isNull);
    },
  );

  blocTest<RingSoundCubit, RingSoundState>(
    'the preview plays one sound at a time, a second tap stops it',
    build: build,
    act: (c) async {
      await c.load();
      await c.choose();
      await c.preview(RingPreview.standard);
      await c.preview(RingPreview.custom);
      await c.preview(RingPreview.custom);
    },
    verify: (c) {
      expect(platform.played, [null, endsWith('.caf')]);
      expect(platform.stops, 1);
      expect(c.state.playing, RingPreview.none);
    },
  );

  test('Default has no file to preview; closing stops the sound', () async {
    final c = build();
    await c.load();
    await c.preview(RingPreview.custom);
    expect(platform.played, isEmpty);
    await c.preview(RingPreview.standard);
    expect(c.state.playing, RingPreview.standard);
    await c.close();
    expect(platform.stops, 1);
  });

  test('choosing stops the preview first', () async {
    final c = build();
    await c.load();
    await c.preview(RingPreview.standard);
    await c.choose();
    expect(platform.stops, 1);
    expect(c.state.playing, RingPreview.none);
    await c.close();
  });
}
