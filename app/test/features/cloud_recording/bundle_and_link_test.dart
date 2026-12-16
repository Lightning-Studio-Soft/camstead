/// What the owner hit after buying Cloud AI (2026-12-14): a hub that isn't
/// linked was a toast with no way on, and a covered camera still asked for
/// $1.29.
library;

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_module.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_recording_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/plan_builder_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/screens/cloud_recording_screen.dart';
import 'package:camstead/features/cloud_recording/presentation/screens/plan_builder_screen.dart';
import 'package:camstead/features/homes/presentation/cubit/hub_link_cubit.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';
import '../account/account_fakes.dart';
import '../homes/homes_fakes.dart';
import '../homes/hub_link_test.dart' show homeOf;
import '../onboarding/setup_guide_cubit_test.dart' show RealHome;
import '../settings/settings_screens_test.dart' show frames;

const storage = StorageUse(usedBytes: 1000, capBytes: 600000000000);

CoveredCamera covers(String cameraId, {CoveredState? state}) => CoveredCamera(
  hubId: DemoHub.hubId,
  cameraId: cameraId,
  name: 'x',
  state: state ?? CoveredState.active,
  streams: const [
    StreamPlan(
      stream: StreamKind.main,
      record: RecordWhat.events,
      retentionDays: 30,
    ),
  ],
);

/// [hub] once it has the plan of every camera [covered].
CloudRecording withPlans(CloudRecording hub, List<CoveredCamera> covered) {
  CloudCameraState state(CloudRecordingCamera c) {
    final at = covered.where((v) => v.cameraId == c.cameraId);
    return at.isEmpty
        ? c.state
        : at.first.state == CoveredState.active
        ? CloudCameraState.active
        : CloudCameraState.off;
  }

  return CloudRecording(
    available: true,
    checkedAt: hub.checkedAt,
    cameras: [
      for (final c in hub.cameras)
        CloudRecordingCamera(
          cameraId: c.cameraId,
          state: state(c),
          usage: c.usage,
          upload: c.upload,
        ),
    ],
  );
}

/// The cloud notices the link: the hub is the account's from then on.
class _LinkingHub extends RealHome {
  _LinkingHub(this.onLinked, this.covered);
  final void Function() onLinked;

  /// What the cloud answers when the hub asks for its plans.
  final List<CoveredCamera> Function() covered;

  @override
  Future<Result<CloudRecording>> refreshCloudRecording() {
    cloudRecordingState = withPlans(DemoHub.cloudRecording(testNow), covered());
    return super.refreshCloudRecording();
  }

  @override
  Future<Result<AccountLink>> linkAccount(String ticket) async {
    final r = await super.linkAccount(ticket);
    if (r.isOk) onLinked();
    return r;
  }
}

void main() {
  late ThemeCubit themes;
  late DemoRecording demo;
  late RealHome hub;
  late FakeHomesRepository homes;
  late HubLinkCubit link;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    final prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    themes = await themeCubit(prefs);
    demo = DemoRecording(testClock);
    homes = FakeHomesRepository()..homeList = Ok([homeOf(DemoHub.hubId)]);
    hub = _LinkingHub(() {
      demo.cloud.notOwned.clear();
      homes.homeList = Ok([homeOf(DemoHub.hubId)]);
    }, () => demo.cloud.covered);
    link = HubLinkCubit(hub: hub, homes: homes, account: () async => sam);
  });
  tearDown(() async {
    await link.close();
    await themes.close();
    await GetIt.I.reset();
  });

  void unlinked() {
    demo.cloud.notOwned.add(DemoHub.hubId);
    homes.homeList = const Ok([]);
  }

  Future<void> show(
    WidgetTester tester,
    Widget view,
    BlocProvider<StateStreamableSource<Object?>> provider,
  ) async {
    tester.view
      ..physicalSize = const Size(1170, 6000)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await tester.runAsync(link.check);
    await tester.pumpWidget(
      themedApp(
        view,
        providers: [
          BlocProvider<ThemeCubit>.value(value: themes),
          BlocProvider<HubLinkCubit>.value(value: link),
          provider,
        ],
      ),
    );
    await frames(tester);
  }

  Future<PlanBuilderCubit> builder(WidgetTester tester) async {
    final cubit = PlanBuilderCubit(
      hub: hub,
      cloud: demo.cloud,
      purchases: demo.purchases,
      cameraId: DemoHub.yardId,
    );
    addTearDown(cubit.close);
    await tester.runAsync(cubit.load);
    await show(
      tester,
      const PlanBuilderView(),
      BlocProvider<PlanBuilderCubit>.value(value: cubit),
    );
    return cubit;
  }

  Future<CloudRecordingCubit> overview(WidgetTester tester) async {
    final cubit = CloudRecordingCubit(
      hub: hub,
      cloud: demo.cloud,
      purchases: demo.purchases,
      looks: const [],
    );
    addTearDown(cubit.close);
    await tester.runAsync(cubit.load);
    await show(
      tester,
      const CloudRecordingView(),
      BlocProvider<CloudRecordingCubit>.value(value: cubit),
    );
    return cubit;
  }

  testWidgets('a plan on an unlinked hub: link it there, then it saves', (
    tester,
  ) async {
    unlinked();
    final cubit = await builder(tester);
    await tester.tap(find.byKey(const Key('cloudRecording.save')));
    await frames(tester);
    expect(find.byKey(const Key('homes.hubLink')), findsOneWidget);
    expect(find.text(sam.email!), findsOneWidget, reason: 'whose account');
    expect(demo.cloud.saved, isEmpty);
    await tester.tap(find.byKey(const Key('homes.hubLink.link')));
    await frames(tester);
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('homes.hubLink')), findsNothing);
    expect(demo.cloud.saved, hasLength(1), reason: 'went on with the plan');
    expect(cubit.state.hasPlan, isTrue);
  });

  testWidgets('a cloud that still refuses doesn’t ask in circles', (
    tester,
  ) async {
    demo.cloud.notOwned.add(DemoHub.hubId);
    await builder(tester);
    await tester.tap(find.byKey(const Key('cloudRecording.save')));
    await frames(tester);
    expect(find.text("The link isn't ready yet"), findsOneWidget);
    await tester.pumpAndSettle(const Duration(seconds: 5));
  });

  testWidgets('a camera the bundle covers has no price and nothing to buy', (
    tester,
  ) async {
    demo.cloud
      ..bundle = storage
      ..covered = [covers(DemoHub.yardId)];
    final cubit = await builder(tester);
    expect(find.textContaining(r'$'), findsNothing);
    expect(find.byKey(const Key('cloudRecording.save')), findsNothing);
    expect(find.text('Included'), findsOneWidget);
    await cubit.save();
    expect(demo.cloud.saved, isEmpty);
    expect(demo.cloud.subscription?.product, isNot(contains('258')));
  });

  testWidgets('a bundle bought since the page opened buys nothing more', (
    tester,
  ) async {
    final before = demo.cloud.subscription;
    final cubit = await builder(tester);
    expect(find.byKey(const Key('cloudRecording.save')), findsOneWidget);
    demo.cloud
      ..bundle = storage
      ..covered = [covers(DemoHub.yardId)];
    await tester.tap(find.byKey(const Key('cloudRecording.save')));
    await frames(tester);
    expect(demo.cloud.saved, isEmpty);
    expect(demo.cloud.subscription, before);
    expect(cubit.state.bundled, isTrue);
    expect(find.byKey(const Key('cloudRecording.save')), findsNothing);
    await tester.pumpAndSettle(const Duration(seconds: 5));
  });

  testWidgets('the overview: every camera included, one left out', (
    tester,
  ) async {
    demo.cloud
      ..bundle = storage
      ..covered = [
        covers(DemoHub.yardId),
        covers(DemoHub.garageId, state: CoveredState.off),
      ];
    final cubit = await overview(tester);
    final yard = find.byKey(
      const Key('cloudRecording.cover.${DemoHub.yardId}'),
    );
    expect(tester.widget<Switch>(yard).value, isTrue);
    expect(find.text('Left out'), findsOneWidget);
    expect(find.text('Off'), findsNothing);
    await tester.tap(yard);
    await frames(tester);
    expect(tester.widget<Switch>(yard).value, isFalse);
    expect(
      cubit.state.plans!.coveredCamera(DemoHub.hubId, DemoHub.yardId)!.state,
      CoveredState.off,
    );
  });

  testWidgets('the overview says first that the hub isn’t linked', (
    tester,
  ) async {
    unlinked();
    demo.cloud.bundle = storage;
    await overview(tester);
    expect(find.byKey(const Key('homes.hubLink.card')), findsOneWidget);
    expect(find.text('After you link'), findsWidgets);
    await tester.tap(find.byKey(const Key('homes.hubLink.open')));
    await frames(tester);
    await tester.tap(find.byKey(const Key('homes.hubLink.link')));
    await frames(tester);
    await tester.pumpAndSettle(const Duration(seconds: 5));
    expect(find.byKey(const Key('homes.hubLink.card')), findsNothing);
    expect(find.text('Starting soon'), findsWidgets);
  });

  testWidgets('plans that can’t be read aren’t “Off”: Retry', (tester) async {
    demo.cloud.offline = true;
    await overview(tester);
    expect(find.byKey(const Key('cloudRecording.plan')), findsNothing);
    demo.cloud.offline = false;
    await tester.tap(find.byKey(const Key('cloudRecording.retry')));
    await frames(tester);
    expect(find.byKey(const Key('cloudRecording.plan')), findsOneWidget);
  });
}
