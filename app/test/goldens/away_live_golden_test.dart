import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/camera_settings_fixtures.dart';
import '../helpers/fake_live.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// The hub inside the app, as a real hub (the fake is the demo hub).
class _PhoneHubRepo extends FakeHubRepository {
  _PhoneHubRepo() : super(clock: testClock);
  @override
  bool get isDemo => false;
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

/// Phone only, off the home's Wi-Fi: the live view says the camera is out
/// of reach, that live view away needs a hub, and See how opens the ways
/// to one (2026-10-18; ADR 0048).
void main() {
  final hub = _PhoneHubRepo();
  final camera = DemoHub.cameras(testNow).first
      .copyWith(status: CameraStatus.connecting);

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    await registerPhoneOnly();
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'camera view away phone only',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      providers: [
        BlocProvider<LiveCubit>(
          create: (_) => _SeededLive(
            hub,
            LiveState(
              cameraId: DemoHub.livingId,
              camera: camera,
              phase: LivePhase.failed,
              failure: const AppFailure(FailureKind.offline),
            ),
          ),
        ),
      ],
      CameraView(hub: hub),
    ),
    pump: precacheThenPump(8),
  );
}
