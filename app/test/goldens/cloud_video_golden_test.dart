import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/camera_settings_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/screens/camera_settings_screen.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/live/presentation/cubit/live_cubit.dart';
import 'package:camstead/features/live/presentation/screens/camera_view_screen.dart';
import 'package:camstead/features/live/presentation/widgets/cloud_video.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/camera_settings_fixtures.dart';
import '../helpers/fake_live.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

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

class _SeededAdd extends AddCameraCubit {
  _SeededAdd(AddCameraState s) : super(fakeHub()) {
    emit(s);
  }
}

/// A sheet as it sits over a screen.
Widget _sheet(String Function(AppLocalizations l) title, Widget child) =>
    Builder(
      builder: (context) {
        final t = context.cs;
        return Scaffold(
          body: Container(
            color: t.colors.scrim.withValues(alpha: 0.45),
            alignment: Alignment.bottomCenter,
            child: Material(
              color: t.colors.surfaceRaised,
              shape: RoundedRectangleBorder(borderRadius: t.radii.sheetTopBr),
              child: Padding(
                padding: const EdgeInsets.only(top: CsSpace.s24),
                child: CsSheet(title: title(context.l10n), child: child),
              ),
            ),
          ),
        );
      },
    );

/// Ring through its cloud (ADR 0061): the question the first time the
/// owner opens a Ring camera, the calm state while it's off (owner and
/// member), the camera settings switch, and Add camera's sign-in and
/// code steps.
void main() {
  const doorbell = Camera(
    id: DemoHub.ringDoorId,
    name: 'Front Porch',
    brand: 'ring',
    model: 'Battery Doorbell Plus',
    host: 'ring-5f1c0b6a9d3e',
    status: CameraStatus.online,
    capabilities: DemoHub.ringDoorbell,
    streams: [
      StreamInfo(
        id: 'main',
        codec: 'h264',
        width: 1920,
        height: 1080,
        fps: 0,
        bitrateKbps: 0,
      ),
      StreamInfo(
        id: 'sub',
        codec: 'h264',
        width: 1920,
        height: 1080,
        fps: 0,
        bitrateKbps: 0,
      ),
    ],
    activity: {'motion': false, 'person': false, 'visitor': false},
    cloudVideo: CloudVideo.off,
  );

  LiveState off() => LiveState(
    cameraId: doorbell.id,
    camera: doorbell,
    phase: LivePhase.failed,
    failure: const AppFailure(
      FailureKind.unknown,
      code: LiveCubit.cloudVideoOffCode,
      status: 409,
    ),
  );

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'cloud video sheet',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 520),
      _sheet(
        (l) => l.cloudVideoTitle('Ring'),
        const CloudVideoAsk(maker: 'ring'),
      ),
    ),
  );

  for (final role in [HubRole.owner, HubRole.member]) {
    final hub = FakeHubRepository(clock: testClock, role: role);
    screenGolden(
      'cloud video off ${role.name}',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        size: const Size(390, 900),
        providers: [
          BlocProvider<LiveCubit>(create: (_) => _SeededLive(hub, off())),
        ],
        CameraView(hub: hub),
      ),
      pump: precacheThenPump(8),
    );
  }

  screenGolden(
    'cloud video settings',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 700),
      BlocProvider<CameraSettingsCubit>(
        create: (_) => SeededCameraSettings(doorbell),
        child: const CameraSettingsView(),
      ),
    ),
  );

  final catalog = demoCatalog();
  final ring = catalog.preset('ring')!;
  AddCameraState at(AddStep step, {AppFailure? failure}) => AddCameraState(
    step: step,
    catalog: catalog,
    catalogBrand: catalog.brandOf(ring.id),
    brandLabel: 'Ring',
    preset: ring,
    codeSentTo: '***00',
    failure: failure,
  );

  for (final (name, state) in [
    ('cloud video sign in', at(AddStep.signIn)),
    (
      'cloud video sign in wrong',
      at(
        AddStep.signIn,
        failure: const AppFailure(
          FailureKind.cameraAuthFailed,
          code: 'camera_auth_failed',
        ),
      ),
    ),
    ('cloud video code', at(AddStep.code)),
    (
      'cloud video code wrong',
      at(
        AddStep.code,
        failure: const AppFailure(
          FailureKind.unknown,
          code: 'maker_code_wrong',
          status: 409,
        ),
      ),
    ),
  ]) {
    screenGolden(
      name,
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        size: const Size(390, 760),
        providers: [
          BlocProvider<AddCameraCubit>(create: (_) => _SeededAdd(state)),
        ],
        const AddCameraView(),
      ),
    );
  }
}
