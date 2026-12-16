import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/cloud_ai/data/fake_ai_cloud.dart';
import 'package:camstead/features/cloud_ai/presentation/cubit/cloud_ai_cubit.dart';
import 'package:camstead/features/cloud_ai/presentation/screens/cloud_ai_screen.dart';
import 'package:camstead/features/homes/presentation/cubit/hub_link_cubit.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';
import '../account/account_fakes.dart';
import '../homes/homes_fakes.dart';
import '../onboarding/setup_guide_cubit_test.dart' show RealHome;

/// The owner bought Cloud AI on a hub that wasn't linked: turning it on
/// was a "failed" toast. Now the page says so first and links it there.
void main() {
  late FakeAiCloud cloud;
  late RealHome hub;
  late FakeHomesRepository homes;

  setUp(() {
    hub = RealHome();
    homes = FakeHomesRepository()..homeList = const Ok([]);
    cloud = FakeAiCloud()
      ..seed(hub.hubId, enabled: false)
      ..notOwned.add(hub.hubId);
  });

  Future<CloudAiCubit> open(WidgetTester tester) async {
    tester.view
      ..physicalSize = const Size(1170, 2532)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    final cubit = CloudAiCubit(
      hubId: hub.hubId,
      cloud: cloud,
      clock: testClock,
      owner: true,
    );
    final link = HubLinkCubit(hub: hub, homes: homes, account: () async => sam);
    addTearDown(cubit.close);
    addTearDown(link.close);
    await tester.runAsync(() async {
      await cubit.load();
      await link.check();
    });
    await tester.pumpWidget(
      themedApp(
        MultiBlocProvider(
          providers: [
            BlocProvider.value(value: cubit),
            BlocProvider.value(value: link),
          ],
          child: const CloudAiView(),
        ),
      ),
    );
    await tester.pump(const Duration(seconds: 1));
    return cubit;
  }

  testWidgets('says first the hub isn’t linked; on links it, then turns on', (
    tester,
  ) async {
    final cubit = await open(tester);
    expect(find.byKey(const Key('homes.hubLink.card')), findsOneWidget);

    await tester.tap(find.byKey(const Key('cloudAi.switch')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('cloudAi.consent.turnOn')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('homes.hubLink')), findsOneWidget);
    expect(find.text(sam.email!), findsOneWidget);

    cloud.notOwned.clear();
    await tester.tap(find.byKey(const Key('homes.hubLink.link')));
    await tester.pumpAndSettle();
    expect(cloud.homes[hub.hubId], isTrue);
    expect(cubit.state.enabled, isTrue);
    expect(find.byKey(const Key('cloudAi.ask')), findsOneWidget);
  });

  testWidgets('a plan without Cloud AI: the toast leads to the plans', (
    tester,
  ) async {
    cloud
      ..notOwned.clear()
      ..entitled = false;
    final cubit = await open(tester);
    await cubit.confirmEnable();
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    expect(find.byKey(const Key('cloudAi.planRequired.plans')), findsOneWidget);
    await tester.pumpAndSettle(const Duration(seconds: 5));
  });

  testWidgets('offline: Retry asks again', (tester) async {
    cloud
      ..notOwned.clear()
      ..failNext = const AppFailure(FailureKind.offline);
    final cubit = await open(tester);
    expect(find.byKey(const Key('cloudAi.offline')), findsOneWidget);
    await tester.tap(find.byKey(const Key('cloudAi.retry')));
    await tester.runAsync(() => Future<void>.delayed(Duration.zero));
    await tester.pump(const Duration(seconds: 1));
    expect(cubit.state.unavailable, isFalse);
    expect(find.byKey(const Key('cloudAi.switch')), findsOneWidget);
  });
}
