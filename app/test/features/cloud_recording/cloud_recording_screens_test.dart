import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_module.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';
import 'package:camstead/features/cloud_recording/domain/recording_price.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_clips_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_recording_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/plan_builder_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/screens/cloud_clips_screen.dart';
import 'package:camstead/features/cloud_recording/presentation/screens/cloud_recording_screen.dart';
import 'package:camstead/features/cloud_recording/presentation/screens/plan_builder_screen.dart';
import 'package:camstead/features/settings/presentation/screens/settings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_video.dart';
import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';
import '../settings/settings_screens_test.dart' show frames;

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
    FakeVideoPlatform.install();
  });
  tearDown(() async {
    await themes.close();
    await GetIt.I.reset();
  });

  Widget app(Widget child, List<BlocProvider> providers) => themedApp(
    child,
    providers: [
      BlocProvider<ThemeCubit>.value(value: themes),
      ...providers,
    ],
  );

  void phoneView(WidgetTester tester) {
    tester.view
      ..physicalSize = const Size(1170, 7000)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
  }

  testWidgets('Settings hides cloud recording without an account', (
    tester,
  ) async {
    await tester.pumpWidget(app(const SettingsScreen(), const []));
    await frames(tester);
    expect(find.byKey(const Key('settings.cloudRecording')), findsNothing);
  });

  testWidgets('the overview: recording, ended, off, and the lapse rules', (
    tester,
  ) async {
    phoneView(tester);
    // The Front Door's plan ends, and the one left pays for the Living Room.
    await tester.runAsync(
      () => demo.cloud.remove(DemoHub.hubId, DemoHub.doorId),
    );
    demo.cloud.subscribe(recordingProductId(tierFor(129)!));
    final cubit = CloudRecordingCubit(
      hub: hub,
      cloud: demo.cloud,
      purchases: demo.purchases,
    );
    await tester.runAsync(cubit.load);
    await tester.pumpWidget(
      app(const CloudRecordingView(), [
        BlocProvider<CloudRecordingCubit>.value(value: cubit),
      ]),
    );
    await frames(tester);
    expect(find.text(r'$1.29 a month'), findsNWidgets(2), reason: 'plan + row');
    expect(find.text('Ended'), findsOneWidget);
    expect(find.text('Off'), findsNWidgets(2));
    expect(find.text('Cloud clips stay 30 days'), findsOneWidget);
    expect(find.byKey(const Key('cloudRecording.manage')), findsOneWidget);
    await cubit.close();
  });

  testWidgets('the plan builder prices each change, then subscribes', (
    tester,
  ) async {
    phoneView(tester);
    final cubit = PlanBuilderCubit(
      hub: hub,
      cloud: demo.cloud,
      purchases: demo.purchases,
      cameraId: DemoHub.yardId,
    );
    await tester.runAsync(cubit.load);
    await tester.pumpWidget(
      app(const PlanBuilderView(), [
        BlocProvider<PlanBuilderCubit>.value(value: cubit),
      ]),
    );
    await frames(tester);
    expect(find.text(r'$1.29 a month'), findsOneWidget);
    expect(find.byKey(const Key('cloudRecording.uploadWarning')), findsNothing);

    await tester.tap(
      find.byKey(const Key('cloudRecording.stream.sub.record.continuous')),
    );
    await frames(tester, 4);
    final price = cubit.state.quote.priceCents;
    expect(price, greaterThan(129));
    expect(find.text(r'$1.29 a month'), findsNothing);
    expect(
      find.byKey(const Key('cloudRecording.uploadWarning')),
      findsOneWidget,
    );

    await tester.tap(
      find.byKey(const Key('cloudRecording.stream.sub.keep.30')),
    );
    await frames(tester, 4);
    expect(cubit.state.quote.priceCents, greaterThan(price));

    // HD on: its card opens.
    await tester.tap(find.byKey(const Key('cloudRecording.stream.main.on')));
    await frames(tester, 4);
    expect(
      find.byKey(const Key('cloudRecording.stream.main.record')),
      findsOneWidget,
    );

    await tester.tap(find.byKey(const Key('cloudRecording.save')));
    await tester.runAsync(() async {
      await Future<void>.delayed(const Duration(milliseconds: 50));
    });
    await frames(tester);
    expect(cubit.state.plan?.state, CameraPlanState.active);
    expect(demo.purchases.asked.last, demo.cloud.subscription!.product);
    expect(find.byKey(const Key('cloudRecording.remove')), findsOneWidget);
    expect(find.byKey(const Key('cloudRecording.clips')), findsOneWidget);
    await cubit.close();
  });

  testWidgets('a schedule: while Away', (tester) async {
    phoneView(tester);
    final cubit = PlanBuilderCubit(
      hub: hub,
      cloud: demo.cloud,
      purchases: demo.purchases,
      cameraId: DemoHub.yardId,
    );
    await tester.runAsync(cubit.load);
    await tester.pumpWidget(
      app(const PlanBuilderView(), [
        BlocProvider<PlanBuilderCubit>.value(value: cubit),
      ]),
    );
    await frames(tester);
    await tester.tap(
      find.byKey(const Key('cloudRecording.stream.sub.record.schedule')),
    );
    await frames(tester, 4);
    // "Every day · 10:00 PM – 6:00 AM next day" (intl's own spaces).
    expect(find.textContaining('Every day · '), findsOneWidget);
    expect(find.textContaining('next day'), findsOneWidget);
    await tester.tap(find.byKey(const Key('cloudRecording.stream.sub.when')));
    await frames(tester);
    await tester.tap(find.byKey(const Key('cloudRecording.schedule.away')));
    await frames(tester, 4);
    await tester.tap(find.byKey(const Key('cloudRecording.schedule.save')));
    await frames(tester);
    expect(find.text('While Away'), findsOneWidget);
    await cubit.close();
  });

  testWidgets('cloud clips: a day of clips, then one plays and shares', (
    tester,
  ) async {
    phoneView(tester);
    final cubit = CloudClipsCubit(
      hub,
      cameraId: DemoHub.livingId,
      clock: testClock,
      sharer: GetIt.I(),
    );
    await tester.runAsync(cubit.load);
    await tester.pumpWidget(
      app(const CloudClipsView(cameraName: 'Living Room'), [
        BlocProvider<CloudClipsCubit>.value(value: cubit),
      ]),
    );
    await frames(tester);
    expect(find.byKey(const Key('cloudClips.days')), findsOneWidget);
    final first = cubit.state.clips.first;
    expect(find.byKey(Key('cloudClips.${first.id}')), findsOneWidget);
    expect(find.byKey(const Key('cloudClips.share')), findsNothing);
    await tester.tap(find.byKey(Key('cloudClips.${first.id}')));
    await tester.runAsync(() async {
      await Future<void>.delayed(const Duration(milliseconds: 50));
    });
    await frames(tester);
    expect(cubit.state.selected, first);
    expect(find.byKey(const Key('cloudClips.share')), findsOneWidget);
    await cubit.close();
  });

  testWidgets('cloud clips unreachable: Retry asks again', (tester) async {
    phoneView(tester);
    final flaky = _FlakyClips();
    final cubit = CloudClipsCubit(
      flaky,
      cameraId: DemoHub.livingId,
      clock: testClock,
      sharer: GetIt.I(),
    );
    await tester.runAsync(cubit.load);
    await tester.pumpWidget(
      app(const CloudClipsView(cameraName: 'Living Room'), [
        BlocProvider<CloudClipsCubit>.value(value: cubit),
      ]),
    );
    await frames(tester);
    flaky.down = false;
    await tester.tap(find.byKey(const Key('cloudClips.retry')));
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 50)),
    );
    await frames(tester);
    expect(find.byKey(const Key('cloudClips.days')), findsOneWidget);
    await cubit.close();
  });
}

/// Camstead cloud can't be reached until [down] is false.
class _FlakyClips extends FakeHubRepository {
  _FlakyClips() : super(clock: testClock, bundle: DiskBundle());

  bool down = true;

  @override
  Future<Result<List<int>>> cloudClipDays(String cameraId, DateTime month) =>
      down
      ? Future.value(
          const Err(
            AppFailure(
              FailureKind.unknown,
              code: 'cloud_unavailable',
              status: 409,
            ),
          ),
        )
      : super.cloudClipDays(cameraId, month);
}
