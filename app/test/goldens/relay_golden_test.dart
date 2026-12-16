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
import 'package:camstead/features/settings/presentation/cubit/hub_settings_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/hub_settings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fake_live.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// A real (not demo) hub on Camstead cloud, at its relay limit.
class _CloudHub extends FakeHubRepository {
  _CloudHub({super.relay}) : super(clock: testClock, bundle: DiskBundle());

  @override
  bool get isDemo => false;

  @override
  HubLink get link => HubLink.online;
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

class _SeededHubSettings extends HubSettingsCubit {
  _SeededHubSettings(super._hub, HubSettingsState s) {
    emit(s);
  }
}

/// Phase 2f (ADR 0015): the relay allowance in Settings → Hub, and live video
/// that waits for the allowance to reset.
void main() {
  late LocalPrefs prefs;
  final resets = DateTime.utc(2026, 11);
  final limited = _CloudHub(
    relay: RelayStatus(
      state: RelayState.limited,
      usedBytes: 1004000000,
      limitBytes: 1000000000,
      resetsAt: resets,
    ),
  );
  final cameras = DemoHub.cameras(testNow);

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'camera view relay limit',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      providers: [
        BlocProvider<LiveCubit>(
          create: (_) => _SeededLive(
            limited,
            LiveState(
              cameraId: DemoHub.livingId,
              camera: cameras.first,
              phase: LivePhase.failed,
              failure: const AppFailure(
                FailureKind.relayLimit,
                code: 'relay_limit',
              ),
            ),
          ),
        ),
      ],
      CameraView(hub: limited),
    ),
    pump: precacheThenPump(8),
  );

  for (final (name, relay) in [
    (
      'hub settings relay',
      RelayStatus(
        state: RelayState.warning,
        usedBytes: 820000000,
        limitBytes: 1000000000,
        resetsAt: resets,
      ),
    ),
    (
      'hub settings relay limited',
      RelayStatus(
        state: RelayState.limited,
        usedBytes: 1004000000,
        limitBytes: 1000000000,
        resetsAt: resets,
      ),
    ),
  ]) {
    screenGolden(
      name,
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        size: const Size(390, 1100),
        providers: [
          BlocProvider<HubSettingsCubit>(
            create: (_) => _SeededHubSettings(
              limited,
              HubSettingsState(
                loading: false,
                route: HubRoute.relay,
                hub: DemoHub.hub(testNow, cameraCount: 4),
                devices: DemoHub.devices(testNow).take(2).toList(),
                cloud: const CloudSettings(
                  mode: CloudMode.camstead,
                  url: 'https://api.mycamstead.com',
                  chosen: true,
                  locked: false,
                  status: CloudStatus.online,
                ),
                relay: relay,
              ),
            ),
          ),
        ],
        const HubSettingsView(),
      ),
    );
  }
}
