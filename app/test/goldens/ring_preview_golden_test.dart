import 'dart:io';

import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fake_live.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// Reaching the hub through the helper (away from home).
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

/// A tap on a doorbell ring (ADR 0023, 2026-12-17): the ring's picture at
/// once while the video connects, the microphone off, Talk and Dismiss at
/// the bottom; through the helper it says so.
void main() {
  final picture = File('assets/demo/door_person.png').readAsBytesSync();
  final door = DemoHub.cameras(testNow)
      .firstWhere((c) => c.id == DemoHub.doorId);

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
  });
  tearDownAll(GetIt.I.reset);

  for (final (name, hub) in [
    ('camera view ring', fakeHub()),
    ('camera view ring away', _AwayHub()),
  ]) {
    screenGolden(
      name,
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        providers: [
          BlocProvider<LiveCubit>(
            create: (_) => _SeededLive(
              hub,
              LiveState(
                cameraId: DemoHub.doorId,
                camera: door,
                placeholder: picture,
                ringing: true,
              ),
            ),
          ),
        ],
        CameraView(hub: hub),
      ),
      // The connecting shimmer never settles.
      pump: precacheThenPump(8),
    );
  }
}
