import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/media_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/sounds/presentation/cubit/sounds_cubit.dart';
import 'package:camstead/features/sounds/presentation/screens/sounds_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';
import 'sounds_cubit_test.dart' show fullSounds;

/// Camera settings → Sounds: sliders save when the finger lifts, tunes come
/// from a picker, an offline chime can't be changed, and nothing here
/// plays a sound.
void main() {
  const door = DemoHub.doorId;

  Future<SoundsCubit> show(WidgetTester tester, FakeHubRepository hub) async {
    // Tall: the list builds lazily.
    tester.view
      ..physicalSize = const Size(1170, 4800)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    final cubit = SoundsCubit(hub, door);
    addTearDown(cubit.close);
    await tester.pumpWidget(
      themedApp(BlocProvider.value(value: cubit, child: const SoundsView())),
    );
    await cubit.load();
    await tester.pumpAndSettle();
    return cubit;
  }

  List<SoundsPatch> writes(FakeHubRepository hub) =>
      hub.mediaWrites.map((w) => w.$2).whereType<SoundsPatch>().toList();

  testWidgets('a volume is saved when the finger lifts, not while it moves', (
    tester,
  ) async {
    final hub = fakeHub()..putSounds(door, fullSounds());
    final cubit = await show(tester, hub);
    final slider = find.descendant(
      of: find.byKey(const Key('sounds.volume.talk')),
      matching: find.byType(Slider),
    );
    final box = tester.getRect(slider);
    final g = await tester.startGesture(box.centerLeft + const Offset(30, 0));
    await tester.pump();
    for (var i = 0; i < 5; i++) {
      await g.moveBy(const Offset(20, 0));
      await tester.pump();
    }
    expect(writes(hub), isEmpty);
    await g.up();
    await tester.pumpAndSettle();
    final patch = writes(hub).single;
    expect(patch.volumes!.keys, ['talk']);
    expect(
      cubit.state.sounds!.volumeOf('talk')!.level.value,
      patch.volumes!['talk'],
    );
  });

  testWidgets("a Home Hub's tune from the picker, with the ten melodies", (
    tester,
  ) async {
    final hub = fakeHub()..putSounds(door, fullSounds());
    await show(tester, hub);
    expect(find.text('City bird'), findsOneWidget);
    await tester.tap(find.byKey(const Key('sounds.tune.visitor')));
    await tester.pumpAndSettle();
    for (final t in [Tunes.alarm, ...Tunes.melodies]) {
      expect(find.byKey(Key('sounds.option.$t')), findsOneWidget, reason: t);
    }
    // An event's tune is never "off".
    expect(find.byKey(const Key('sounds.option.off')), findsNothing);
    await tester.tap(find.byKey(const Key('sounds.option.goodday')));
    await tester.pumpAndSettle();
    expect(writes(hub).single.tunes, const [
      EventTune(event: 'visitor', tune: 'goodday'),
    ]);
    expect(find.text('Good day'), findsOneWidget);
  });

  testWidgets("a chime's tune can be off, never the alarm", (tester) async {
    final hub = fakeHub()..putSounds(door, fullSounds());
    await show(tester, hub);
    await tester.tap(find.byKey(const Key('sounds.chime.3.tune.visitor')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('sounds.option.alarm')), findsNothing);
    await tester.tap(find.byKey(const Key('sounds.option.off')));
    await tester.pumpAndSettle();
    expect(writes(hub).single.chimes!.single.tunes, const [
      ChimeTune(kind: 'visitor', tune: null),
    ]);
    await tester.tap(find.byKey(const Key('sounds.chime.3.led')));
    await tester.pumpAndSettle();
    expect(writes(hub).last.chimes!.single.led, isFalse);
  });

  testWidgets('an offline chime is shown, not changed', (tester) async {
    final hub = fakeHub();
    await show(tester, hub);
    expect(find.byKey(const Key('sounds.chime.5.offline')), findsOneWidget);
    expect(find.text('Kitchen'), findsOneWidget);
    await tester.tap(find.byKey(const Key('sounds.chime.5.offline')));
    await tester.pumpAndSettle();
    expect(writes(hub), isEmpty);
  });

  testWidgets('nothing here plays a sound: no test or play button', (
    tester,
  ) async {
    await show(tester, fakeHub()..putSounds(door, fullSounds()));
    expect(find.byKey(const Key('sounds.silent')), findsOneWidget);
    for (final word in ['Play', 'Test', 'Preview', 'Ring', 'Try']) {
      expect(find.text(word), findsNothing, reason: word);
    }
    expect(find.textContaining('Test'), findsNothing);
    for (final icon in [CsIcons.play, CsIconsFill.play, CsIcons.playCircle]) {
      expect(find.byIcon(icon), findsNothing);
    }
    // Only the reload is a button; every other control is a row.
    expect(find.byType(IconButton), findsOneWidget);
    expect(find.byType(CsButton), findsNothing);
  });

  testWidgets('the E1 Pro: its speaker only', (tester) async {
    final hub = fakeHub()
      ..putSounds(
        door,
        const CameraSounds(
          revision: 'r',
          volumes: [
            SoundVolume(
              kind: VolumeKind.speaker,
              level: DetectionLevel(value: 90, min: 0, max: 100),
            ),
          ],
        ),
      );
    await show(tester, hub);
    expect(find.byKey(const Key('sounds.volume.speaker')), findsOneWidget);
    expect(find.byKey(const Key('sounds.doorbellButton')), findsNothing);
    expect(find.text('Home Hub tunes'), findsNothing);
  });
}
