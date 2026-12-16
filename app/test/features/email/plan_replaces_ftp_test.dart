import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_module.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/plan_builder_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/screens/plan_builder_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';
import '../settings/settings_screens_test.dart' show frames;

/// Phone only: the camera has one FTP destination. A plan for a camera
/// that uploads to its owner's own server says it replaces it and asks
/// before turning that off (ADR 0037).
void main() {
  late ThemeCubit themes;
  late FakeHubRepository hub;
  late DemoRecording demo;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    final prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    themes = await themeCubit(prefs);
    hub = fakeHub();
    demo = DemoRecording(testClock);
  });
  tearDown(() async {
    await themes.close();
    await GetIt.I.reset();
  });

  testWidgets("a plan asks before replacing the owner's FTP", (tester) async {
    tester.view
      ..physicalSize = const Size(1170, 7000)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await tester.runAsync(() async {
      final f = (await hub.cameraFtp(DemoHub.livingId)).valueOrNull!;
      await hub.setCameraFtp(
        DemoHub.livingId,
        CameraFtpPatch(
          revision: f.revision,
          enabled: true,
          server: 'nas.local',
        ),
      );
    });
    hub.ftpWrites.clear();
    final cubit = PlanBuilderCubit(
      hub: hub,
      cloud: demo.cloud,
      purchases: demo.purchases,
      cameraId: DemoHub.livingId,
      selfUpload: true,
    );
    addTearDown(cubit.close);
    await tester.runAsync(cubit.load);
    // A change to save (the demo account may already have a plan here).
    final stream = cubit.state.draft.first.stream;
    cubit.setRetention(
      stream,
      cubit.state.draft.first.retentionDays == 30 ? 7 : 30,
    );
    expect(cubit.state.canSave, isTrue);
    await tester.pumpWidget(
      themedApp(
        const PlanBuilderView(),
        providers: [
          BlocProvider<ThemeCubit>.value(value: themes),
          BlocProvider<PlanBuilderCubit>.value(value: cubit),
        ],
      ),
    );
    await frames(tester);
    expect(find.byKey(const Key('cloudRecording.ownFtp')), findsOneWidget);
    expect(find.text('Replaces your FTP upload'), findsOneWidget);

    // Cancel: nothing changes on the camera.
    await tester.tap(find.byKey(const Key('cloudRecording.save')));
    await frames(tester);
    expect(find.text('Replace your FTP upload?'), findsOneWidget);
    await tester.tap(find.text('Cancel'));
    await frames(tester);
    expect(hub.ftpWrites, isEmpty);

    // Replace: the owner's upload goes off, then the plan is saved.
    await tester.tap(find.byKey(const Key('cloudRecording.save')));
    await frames(tester);
    await tester.tap(find.byKey(const Key('cloudRecording.replaceFtp')));
    await tester.runAsync(() => Future<void>.delayed(Duration.zero));
    await frames(tester, 40);
    expect(hub.ftpWrites.single.$2.enabled, isFalse);
    expect(hub.ftpWrites.single.$2.server, isNull);
    expect(find.byKey(const Key('cloudRecording.ownFtp')), findsNothing);
  });
}
