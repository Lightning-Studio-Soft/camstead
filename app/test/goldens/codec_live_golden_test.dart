import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/builtin_palettes.dart';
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
  _SeededLive(HubRepository hub, LiveState s)
    : super(
        hub: hub,
        engine: FakeLiveEngine(decodable: {'h264'}),
        sharer: RecordingSharer(),
        clock: testClock,
        cameraId: s.cameraId,
      ) {
    emit(s);
  }
}

/// A camera that sends H.265 only, on a phone that can't decode it (ADR
/// 0049): the live view says it can't play H.265 video and what the owner
/// can do (set the camera to H.264), with Retry. HD isn't offered: its
/// main stream is H.265 too.
void main() {
  final hub = _RealHub();
  final base = DemoHub.cameras(testNow).first;
  final camera = Camera.fromJson({
    ...base.toJson(),
    // The owner can switch it right here (ADR 0051).
    'capabilities': {...base.capabilities.toJson(), 'codecSwitch': true},
    'streams': [
      for (final s in base.streams) {...s.toJson(), 'codec': 'h265'},
    ],
  });
  LiveState failed() => LiveState(
    cameraId: DemoHub.livingId,
    camera: camera,
    phase: LivePhase.failed,
    decodes: const {'h264'},
    failure: const AppFailure(
      FailureKind.unknown,
      code: LiveCubit.codecUnsupportedCode,
    ),
  );

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'camera view codec unsupported',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      providers: [
        BlocProvider<LiveCubit>(create: (_) => _SeededLive(hub, failed())),
      ],
      CameraView(hub: hub),
    ),
    pump: precacheThenPump(8),
  );

  testWidgets('says why, offers Switch, no LIVE badge, and offers no HD', (
    tester,
  ) async {
    await tester.pumpWidget(
      phone(
        spec: BuiltinPalettes.lagoon,
        scale: 1,
        size: const Size(390, 1100),
        providers: [
          BlocProvider<LiveCubit>(create: (_) => _SeededLive(hub, failed())),
        ],
        CameraView(hub: hub),
      ),
    );
    await tester.pump(const Duration(milliseconds: 500));
    expect(
      tester.widget<Text>(find.byKey(const Key('live.failureText'))).data,
      "Can't play this video",
    );
    expect(find.text("Switch the camera's format"), findsOneWidget);
    // The owner switches it here; no LIVE badge over a picture that isn't.
    expect(find.byKey(const Key('live.codecSwitch')), findsOneWidget);
    expect(find.byKey(const Key('live.retry')), findsNothing);
    expect(find.text('LIVE'), findsNothing);
    expect(find.byKey(const Key('live.hd')), findsNothing);
  });
}
