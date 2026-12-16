import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/cloud_ai/data/fake_ai_cloud.dart';
import 'package:camstead/features/cloud_ai/domain/ai_offer.dart';
import 'package:camstead/features/homes/presentation/cubit/hub_link_cubit.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:camstead/features/plans/presentation/screens/plus_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';

import '../../helpers/themed.dart';
import '../account/account_fakes.dart';
import '../homes/homes_fakes.dart';
import '../homes/hub_link_test.dart' show homeOf;
import '../onboarding/setup_guide_cubit_test.dart' show RealHome;
import 'plans_fakes.dart';

/// The owner bought Cloud AI and couldn't tell what it did, or that the
/// hub had to be linked first (2026-12-14).
void main() {
  late RealHome hub;
  late FakeHomesRepository homes;

  setUp(() {
    hub = RealHome();
    homes = FakeHomesRepository()..homeList = const Ok([]);
  });
  tearDown(GetIt.I.reset);

  Future<SeededPlans> pump(WidgetTester tester, PlansState s) async {
    final offer = AiOffer(FakeAiCloud());
    await offer.refresh();
    GetIt.I.registerSingleton<AiOffer>(offer);
    tester.view
      ..physicalSize = const Size(1170, 9000)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    final cubit = SeededPlans(s);
    final link = HubLinkCubit(hub: hub, homes: homes, account: () async => sam);
    addTearDown(link.close);
    await tester.runAsync(link.check);
    await tester.pumpWidget(
      themedApp(
        const PlusView(),
        providers: [
          BlocProvider<PlansCubit>.value(value: cubit),
          BlocProvider<HubLinkCubit>.value(value: link),
        ],
      ),
    );
    await tester.pumpAndSettle();
    return cubit;
  }

  testWidgets('Cloud AI: named, what it does, and where', (tester) async {
    homes.homeList = Ok([homeOf(hub.hubId)]);
    await pump(tester, plansState(entitlements: cloudAi));
    expect(
      tester.widget<Text>(find.byKey(const Key('plans.planName'))).data,
      'Cloud AI',
    );
    expect(find.text('Every camera, event clips up to 180 days'), findsOne);
    expect(find.byKey(const Key('plans.now.ai')), findsOneWidget);
    expect(find.text('Turn on descriptions and Ask'), findsOneWidget);
    expect(find.byKey(const Key('homes.hubLink.card')), findsNothing);
  });

  testWidgets('Unlimited 30: recording only', (tester) async {
    homes.homeList = Ok([homeOf(hub.hubId)]);
    await pump(tester, plansState(entitlements: unlimited30));
    expect(find.text('Every camera, event clips for 30 days'), findsOne);
    expect(find.byKey(const Key('plans.now.ai')), findsNothing);
  });

  testWidgets('a bundle on an unlinked hub: the card, and the link at once', (
    tester,
  ) async {
    final cubit = await pump(tester, plansState(entitlements: cloudAi));
    expect(find.byKey(const Key('homes.hubLink.card')), findsOneWidget);
    expect(find.byKey(const Key('homes.hubLink')), findsNothing);
    cubit.push(cubit.state.copyWith(effect: PlansEffect.purchased));
    await tester.runAsync(() => Future<void>.delayed(Duration.zero));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('homes.hubLink')), findsOneWidget);
    expect(find.text(sam.email!), findsWidgets);
    await tester.tap(find.byKey(const Key('homes.hubLink.link')));
    await tester.runAsync(() => Future<void>.delayed(Duration.zero));
    await tester.pumpAndSettle();
    expect(hub.accountState.linked, isTrue);
    expect(find.byKey(const Key('homes.hubLink')), findsNothing);
  });

  testWidgets('Plus without a bundle asks nothing', (tester) async {
    final cubit = await pump(tester, plansState(entitlements: plusActive));
    cubit.push(cubit.state.copyWith(effect: PlansEffect.purchased));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('homes.hubLink')), findsNothing);
    expect(find.byKey(const Key('plans.now')), findsNothing);
  });
}
