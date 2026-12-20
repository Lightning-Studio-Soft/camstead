import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/theme/theme_spec.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fake_live.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// Through the helper, away from home.
class _AwayHub extends FakeHubRepository {
  _AwayHub() : super(clock: testClock);
  @override
  HubRoute get route => HubRoute.relay;
}

class _SeededLive extends LiveCubit {
  _SeededLive(HubRepository hub, LiveState s)
    : super(
        hub: hub,
        engine: FakeLiveEngine(),
        sharer: RecordingSharer(),
        clock: testClock,
        cameraId: s.cameraId,
      ) {
    emit(s);
  }
}

/// The live view while it waits for the video (2026-12-20): a spinner and
/// the words: a small pill near the bottom over a picture, a card in the
/// middle with none, clear of a ring's Talk and Dismiss.
void main() {
  final hub = fakeHub();
  final door = DemoHub.cameras(testNow)
      .firstWhere((c) => c.id == DemoHub.doorId);

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDownAll(GetIt.I.reset);

  Widget page(
    ThemeSpec spec,
    double scale,
    LiveState s, {
    HubRepository? over,
  }) => phone(
    spec: spec,
    scale: scale,
    providers: [
      BlocProvider<LiveCubit>(create: (_) => _SeededLive(over ?? hub, s)),
    ],
    CameraView(hub: over ?? hub),
  );

  final picture = assetBytes(DemoHub.sceneAsset(DemoHub.doorId));

  // The alert's picture under the pill.
  screenGolden(
    'live connecting',
    (spec, scale) => page(
      spec,
      scale,
      LiveState(cameraId: DemoHub.doorId, camera: door, placeholder: picture),
    ),
    pump: precacheThenPump(8),
  );

  // A ring: Talk and Dismiss at the bottom, the pill above them.
  screenGolden(
    'live connecting ring',
    (spec, scale) => page(
      spec,
      scale,
      LiveState(
        cameraId: DemoHub.doorId,
        camera: door,
        placeholder: picture,
        ringing: true,
      ),
    ),
    pump: precacheThenPump(8),
  );

  // The video froze and is being opened again: the same pill over the last
  // frame, and the title doesn't say it too.
  screenGolden(
    'live reconnecting',
    (spec, scale) => page(
      spec,
      scale,
      LiveState(
        cameraId: DemoHub.doorId,
        camera: door,
        placeholder: picture,
        phase: LivePhase.playing,
        stalled: true,
      ),
    ),
    pump: precacheThenPump(8),
  );

  // No picture yet, through the helper.
  screenGolden(
    'live connecting away',
    (spec, scale) => page(
      spec,
      scale,
      LiveState(cameraId: DemoHub.doorId, camera: door),
      over: _AwayHub(),
    ),
    pump: precacheThenPump(8),
  );
}
