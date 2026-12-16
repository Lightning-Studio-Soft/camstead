import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/builtin_palettes.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fake_live.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// A real hub (the fake is the demo hub).
class _RealHub extends FakeHubRepository {
  _RealHub() : super(clock: testClock);
  @override
  bool get isDemo => false;
}

class _SeededLive extends LiveCubit {
  _SeededLive(HubRepository hub, LiveState s, {required bool sound})
    : super(
        hub: hub,
        engine: FakeLiveEngine(sound: sound),
        sharer: RecordingSharer(),
        clock: testClock,
        cameraId: s.cameraId,
      ) {
    emit(s);
  }
}

/// A Linux with no sound server (docs/qa/2026-12-05-v1-final/linux-audio):
/// the live video plays, and where Sound and Talk would be it says there's
/// no sound on this computer.
void main() {
  final hub = _RealHub();
  final camera = DemoHub.cameras(testNow).first;
  LiveState playing() => LiveState(
    cameraId: camera.id,
    camera: camera,
    phase: LivePhase.playing,
    view: FakeConnection('sub', cameraId: camera.id, audio: false)..play(),
  );

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
  });
  tearDownAll(GetIt.I.reset);

  Widget view({required bool sound, ThemeSpec? spec, double scale = 1}) =>
      phone(
        spec: spec ?? BuiltinPalettes.lagoon,
        scale: scale,
        size: const Size(390, 1100),
        providers: [
          BlocProvider<LiveCubit>(
            create: (_) => _SeededLive(hub, playing(), sound: sound),
          ),
        ],
        CameraView(hub: hub),
      );

  screenGolden(
    'camera view no sound',
    (spec, scale) => view(sound: false, spec: spec, scale: scale),
    pump: precacheThenPump(8),
  );

  testWidgets('no sound: the note, no Sound or Talk', (tester) async {
    await tester.pumpWidget(view(sound: false));
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.byKey(const Key('live.noSound')), findsOneWidget);
    expect(find.text('No sound on this computer'), findsOneWidget);
    expect(find.byKey(const Key('live.sound')), findsNothing);
    expect(find.byKey(const Key('live.talk')), findsNothing);
  });

  testWidgets('at large text: the icon alone, its words for a reader', (
    tester,
  ) async {
    await tester.pumpWidget(view(sound: false, scale: 2));
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.byKey(const Key('live.noSound')), findsOneWidget);
    expect(find.text('No sound on this computer'), findsNothing);
    expect(find.bySemanticsLabel('No sound on this computer'), findsOneWidget);
  });

  testWidgets('with sound: Sound and Talk, no note', (tester) async {
    await tester.pumpWidget(view(sound: true));
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.byKey(const Key('live.noSound')), findsNothing);
    expect(find.byKey(const Key('live.sound')), findsOneWidget);
    expect(find.byKey(const Key('live.talk')), findsOneWidget);
  });
}
