import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/cloud_ai/data/fake_ai_cloud.dart';
import 'package:camstead/features/cloud_ai/domain/ai_offer.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:camstead/features/plans/presentation/screens/get_more_sheet.dart';
import 'package:camstead/features/plans/presentation/screens/plus_screen.dart';
import 'package:camstead/features/plans/presentation/widgets/plan_widgets.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';
import 'plans_fakes.dart';

void main() {
  setUp(() {
    CsToastController.global.reset();
    GetIt.I.registerSingleton<AppClock>(AppClock(testClock));
  });
  tearDown(GetIt.I.reset);

  /// Settles, or pumps a second of frames while a spinner turns (a
  /// purchase under way never settles).
  Future<void> settleOrPump(WidgetTester tester, PlansState s) async {
    if (s.busy == null && s.checkout == null) {
      await tester.pumpAndSettle();
      return;
    }
    for (var i = 0; i < 10; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  Future<SeededPlans> pumpPlus(WidgetTester tester, PlansState s) async {
    tester.view
      ..physicalSize = const Size(1170, 12000)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    final cubit = SeededPlans(s);
    await tester.pumpWidget(
      themedApp(
        const PlusView(),
        providers: [BlocProvider<PlansCubit>.value(value: cubit)],
      ),
    );
    await settleOrPump(tester, s);
    return cubit;
  }

  // Whether the cloud offers Cloud AI is asked again when the screen opens:
  // the owner may have switched it since launch (ADR 0116, 2026-12-05).
  testWidgets('opening asks whether the cloud offers Cloud AI', (tester) async {
    final cloud = FakeAiCloud(available: false);
    final offer = AiOffer(cloud);
    GetIt.I.registerSingleton<AiOffer>(offer);
    await tester.runAsync(offer.refresh);
    expect(offer.offered, isFalse);
    cloud.available = true;
    await pumpPlus(tester, plansState());
    await tester.runAsync(pumpEventQueue);
    expect(offer.offered, isTrue);
  });

  testWidgets('free: the free month first, Founder price, buy and restore', (
    tester,
  ) async {
    final cubit = await pumpPlus(tester, plansState());
    expect(cubit.loads, 1, reason: 'asks the cloud on open');
    expect(find.text('Free plan'), findsOneWidget);
    expect(find.text('1 month free'), findsWidgets);
    // Plus monthly and Extra relay 25 GB cost the same since 2026-10-27.
    expect(
      find.descendant(
        of: find.byKey(const Key('plans.monthly')),
        matching: find.text(r'$2.49 a month'),
      ),
      findsOneWidget,
    );
    expect(find.text(r'$59.99 once'), findsOneWidget, reason: 'Founder');
    expect(find.text('988 left, until Jan 10'), findsOneWidget);
    // Lifetime isn't a promise of forever (the terms, 2026-12-14).
    expect(find.text('Lasts as long as our cloud runs'), findsOneWidget);

    await tester.tap(
      find.descendant(
        of: find.byKey(const Key('plans.monthly')),
        matching: find.text('Try free'),
      ),
    );
    await tester.tap(find.byKey(const Key('plans.topup')));
    await tester.tap(find.byKey(const Key('plans.extra.50')));
    await tester.tap(find.byKey(const Key('plans.restore')));
    expect(cubit.bought, [
      PlanProducts.plusMonthly,
      PlanProducts.topup10,
      PlanProducts.extra50,
    ]);
    expect(cubit.restores, 1);
  });

  testWidgets('Plus monthly: its card is Current, Yearly switches', (
    tester,
  ) async {
    final cubit = await pumpPlus(tester, plansState(entitlements: plusActive));
    Finder inCard(String card, Finder f) =>
        find.descendant(of: find.byKey(Key('plans.$card')), matching: f);
    expect(inCard('monthly', find.text('Current')), findsOneWidget);
    expect(inCard('monthly', find.byType(CsButton)), findsNothing);
    expect(inCard('yearly', find.text('Switch')), findsOneWidget);
    await tester.tap(inCard('yearly', find.text('Switch')));
    expect(cubit.bought, [PlanProducts.plusYearly]);
  });

  testWidgets('grace says until when the payment can be fixed', (tester) async {
    await pumpPlus(tester, plansState(entitlements: plusGrace));
    expect(find.text('Payment failed. Fix by Oct 26'), findsOneWidget);
    expect(
      find.descendant(
        of: find.byKey(const Key('plans.yearly')),
        matching: find.text('Current'),
      ),
      findsOneWidget,
    );
  });

  testWidgets('signed out: the plans show, with Sign in first', (tester) async {
    await pumpPlus(tester, plansState(signedIn: false));
    expect(find.byKey(const Key('plans.signIn')), findsOneWidget);
    expect(find.byKey(const Key('plans.monthly')), findsOneWidget);
  });

  testWidgets('Lifetime Plus: no Plus to buy; its Extra relay is checked', (
    tester,
  ) async {
    await pumpPlus(
      tester,
      plansState(entitlements: lifetimeExtra, offer: closedOffer),
    );
    expect(find.text('Lifetime Plus'), findsWidgets);
    expect(find.text('Lifetime'), findsOneWidget);
    expect(find.byKey(const Key('plans.monthly')), findsNothing);
    expect(
      find.descendant(
        of: find.byKey(const Key('plans.extra.25')),
        matching: find.byIcon(CsIconsFill.checkCircle),
      ),
      findsOneWidget,
    );
  });

  testWidgets('an expired plan says when it ended, in the warning color', (
    tester,
  ) async {
    await pumpPlus(tester, plansState(entitlements: plusExpired));
    expect(find.text('Ended Oct 1'), findsOneWidget);
    expect(find.text('3 GB of top-ups left'), findsOneWidget);
    expect(find.text('Back to 1 GB a month'), findsOneWidget);
  });

  testWidgets('a purchase under way shows a spinner on its card', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(1170, 12000)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    final cubit = SeededPlans(plansState(busy: PlanProducts.plusYearly));
    await tester.pumpWidget(
      themedApp(
        const PlusView(),
        providers: [BlocProvider<PlansCubit>.value(value: cubit)],
      ),
    );
    await tester.pump();
    expect(
      find.descendant(
        of: find.byKey(const Key('plans.yearly')),
        matching: find.byType(CircularProgressIndicator),
      ),
      findsOneWidget,
    );
  });

  testWidgets('another account: Move here moves it', (tester) async {
    final cubit = await pumpPlus(tester, plansState());
    cubit.push(
      cubit.state.copyWith(
        toMove: () => applePurchase(PlanProducts.plusYearly),
        effect: PlansEffect.otherAccount,
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Bought on another account'), findsOneWidget);
    await tester.tap(find.byKey(const Key('plans.moveHere')));
    await tester.pumpAndSettle();
    expect(cubit.moves, 1);
  });

  testWidgets('restored: says how many', (tester) async {
    final cubit = await pumpPlus(tester, plansState());
    cubit.push(
      plansState().copyWith(restoredCount: 2, effect: PlansEffect.restored),
    );
    for (var i = 0; i < 5; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    expect(find.text('2 purchases restored'), findsOneWidget);
    await tester.pumpAndSettle(const Duration(seconds: 5));
  });

  group('on a computer: Stripe (ADR 0110)', () {
    Finder inCard(String card, Finder f) =>
        find.descendant(of: find.byKey(Key('plans.$card')), matching: f);

    testWidgets('Refresh and Manage instead of Restore; paid through Stripe', (
      tester,
    ) async {
      final cubit = await pumpPlus(
        tester,
        plansState(store: PurchaseStore.stripe, entitlements: plusStripe),
      );
      expect(find.byKey(const Key('plans.restore')), findsNothing);
      expect(find.text('Paid through Stripe, in US dollars.'), findsOneWidget);
      expect(find.text('Free month until Nov 25'), findsOneWidget);
      await tester.tap(find.byKey(const Key('plans.manage')));
      await tester.tap(find.byKey(const Key('plans.refresh')));
      expect((cubit.manages, cubit.refreshes), (1, 1));
    });

    testWidgets('nothing bought through Stripe: no Manage', (tester) async {
      await pumpPlus(tester, plansState(store: PurchaseStore.stripe));
      expect(find.byKey(const Key('plans.manage')), findsNothing);
      expect(find.byKey(const Key('plans.refresh')), findsOneWidget);
    });

    testWidgets('the portal said 404: Manage hides', (tester) async {
      await pumpPlus(
        tester,
        plansState(
          store: PurchaseStore.stripe,
          entitlements: plusStripe,
          noPortal: true,
        ),
      );
      expect(find.byKey(const Key('plans.manage')), findsNothing);
    });

    testWidgets(
      'Finish in your browser: Refresh, Cancel, nothing else to buy',
      (tester) async {
        final cubit = await pumpPlus(
          tester,
          plansState(
            store: PurchaseStore.stripe,
            checkout: PlanProducts.plusYearly,
          ),
        );
        expect(find.text('Finish in your browser'), findsOneWidget);
        expect(
          inCard('yearly', find.byType(CircularProgressIndicator)),
          findsOneWidget,
        );
        // Another purchase waits for this one.
        await tester.tap(inCard('monthly', find.text('Try free')));
        expect(cubit.bought, isEmpty);
        await tester.tap(find.byKey(const Key('plans.checkout.refresh')));
        await tester.tap(find.byKey(const Key('plans.checkout.cancel')));
        expect((cubit.refreshes, cubit.cancels), (1, 1));
      },
    );

    // At 2× text "Refresh" broke as "Refres/h" in the half-width button.
    for (final (scale, stacked) in [(1.0, false), (2.0, true)]) {
      testWidgets('Finish in your browser at $scale× text: '
          '${stacked ? 'stacked' : 'side by side'}', (tester) async {
        tester.view
          ..physicalSize = const Size(390, 844)
          ..devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(
          themedApp(
            Builder(
              builder: (context) => MediaQuery(
                data: MediaQuery.of(context)
                    .copyWith(textScaler: TextScaler.linear(scale)),
                child: Scaffold(
                  body: Padding(
                    padding: const EdgeInsets.all(16),
                    child: CheckoutWaitCard(
                      refreshing: false,
                      onRefresh: () {},
                      onCancel: () {},
                    ),
                  ),
                ),
              ),
            ),
          ),
        );
        final refresh = tester.getRect(
          find.byKey(const Key('plans.checkout.refresh')),
        );
        final cancel = tester.getRect(
          find.byKey(const Key('plans.checkout.cancel')),
        );
        expect(cancel.top >= refresh.bottom, stacked);
        // One line each: the label's height is one line of its text.
        final label = tester.getSize(
          find.descendant(
            of: find.byKey(const Key('plans.checkout.refresh')),
            matching: find.text('Refresh'),
          ),
        );
        expect(label.height, lessThan(14 * scale * 1.6));
      });
    }

    testWidgets('⌘R and Ctrl+R refresh', (tester) async {
      final cubit = await pumpPlus(
        tester,
        plansState(store: PurchaseStore.stripe),
      );
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyR);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.metaLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyR);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.metaLeft);
      expect(cubit.refreshes, 2);
    });

    testWidgets('Plus renews in the App Store: no switching here', (
      tester,
    ) async {
      final cubit = await pumpPlus(
        tester,
        plansState(store: PurchaseStore.stripe, entitlements: plusActive),
      );
      expect(inCard('monthly', find.text('Current')), findsOneWidget);
      await tester.tap(inCard('yearly', find.text('Switch')));
      expect(cubit.bought, isEmpty);
      expect(find.text('Change or cancel in the App Store.'), findsOneWidget);
    });

    testWidgets('plan_elsewhere: where it renews, change it there', (
      tester,
    ) async {
      final cubit = await pumpPlus(
        tester,
        plansState(store: PurchaseStore.stripe, entitlements: plusActive),
      );
      cubit.push(
        cubit.state.copyWith(
          failure: () => cloudFailure('plan_elsewhere', 409),
          effect: PlansEffect.planElsewhere,
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('Renews in the App Store'), findsOneWidget);
      expect(find.text('Change or cancel it there'), findsOneWidget);
      await tester.tap(find.byKey(const Key('plans.elsewhere.done')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('plans.elsewhere')), findsNothing);
    });

    testWidgets('it renews through Stripe already: Manage from the toast', (
      tester,
    ) async {
      final cubit = await pumpPlus(
        tester,
        plansState(store: PurchaseStore.stripe, entitlements: plusStripe),
      );
      cubit.push(cubit.state.copyWith(effect: PlansEffect.alreadyYours));
      for (var i = 0; i < 5; i++) {
        await tester.pump(const Duration(milliseconds: 100));
      }
      expect(find.text('You have this already'), findsOneWidget);
      await tester.tap(find.byKey(const Key('plans.alreadyYours.manage')));
      expect(cubit.manages, 1);
      await tester.pumpAndSettle(const Duration(seconds: 5));
    });

    testWidgets('a phone with a Stripe plan: its status, no link', (
      tester,
    ) async {
      final cubit = await pumpPlus(
        tester,
        plansState(entitlements: plusStripe),
      );
      expect(find.text('Free month until Nov 25'), findsOneWidget);
      expect(find.text('Change or cancel on your computer.'), findsOneWidget);
      expect(find.byKey(const Key('plans.manage')), findsNothing);
      expect(find.byKey(const Key('plans.restore')), findsOneWidget);
      // Switching in the App Store would pay twice.
      await tester.tap(inCard('yearly', find.text('Switch')));
      expect(cubit.bought, isEmpty);
    });

    testWidgets('a wide window: the plans beside relay and recording', (
      tester,
    ) async {
      tester.view
        ..physicalSize = const Size(1280, 1400)
        ..devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        themedApp(
          const PlusView(),
          providers: [
            BlocProvider<PlansCubit>.value(
              value: SeededPlans(plansState(store: PurchaseStore.stripe)),
            ),
          ],
        ),
      );
      await tester.pumpAndSettle();
      final status = tester.getRect(find.byKey(const Key('plans.status')));
      final relay = tester.getRect(find.byKey(const Key('plans.topup')));
      expect(relay.left, greaterThan(status.right), reason: 'two columns');
    });
  });

  group('Get more', () {
    final limited = RelayStatus(
      state: RelayState.limited,
      usedBytes: 1004000000,
      limitBytes: 1000000000,
      resetsAt: DateTime.utc(2026, 11),
    );

    Future<(SeededPlans, Future<bool> Function())> openSheet(
      WidgetTester tester,
      PlansState s,
    ) async {
      tester.view
        ..physicalSize = const Size(1170, 2532)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      final cubit = SeededPlans(s);
      GetIt.I.registerSingleton<PlansCubit>(cubit);
      Future<bool>? result;
      await tester.pumpWidget(
        themedApp(
          Builder(
            builder: (context) => Center(
              child: TextButton(
                onPressed: () =>
                    result = showGetMoreSheet(context, relay: limited),
                child: const Text('open'),
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('open'));
      await settleOrPump(tester, s);
      return (cubit, () => result!);
    }

    testWidgets('offers a top-up, Extra relay and Plus; buying closes it', (
      tester,
    ) async {
      final (cubit, result) = await openSheet(tester, plansState());
      expect(find.text('Get more away viewing'), findsOneWidget);
      expect(find.text('1.0 GB of 1 GB used · Resets Nov 1'), findsOneWidget);
      expect(find.byKey(const Key('plans.extra.25')), findsOneWidget);
      expect(find.byKey(const Key('plans.extra.100')), findsOneWidget);
      expect(find.byKey(const Key('plans.extra.50')), findsNothing);
      await tester.tap(find.byKey(const Key('plans.topup')));
      await tester.tap(find.byKey(const Key('plans.getMore.plus')));
      expect(cubit.bought, [PlanProducts.topup10, PlanProducts.plusMonthly]);

      cubit.push(
        cubit.state.copyWith(
          entitlements: () => plusTrial,
          effect: PlansEffect.purchased,
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('Get more away viewing'), findsNothing);
      expect(await result(), isTrue);
      await tester.pumpAndSettle(const Duration(seconds: 5));
    });

    // Two screens listen at once: one thank-you, not "×2" (2026-12-14).
    testWidgets('over Plus, a purchase is thanked once', (tester) async {
      final cubit = await pumpPlus(tester, plansState());
      GetIt.I.registerSingleton<PlansCubit>(cubit);
      unawaited(
        showGetMoreSheet(tester.element(find.byType(PlusView)), relay: limited),
      );
      await tester.pumpAndSettle();
      cubit.push(
        cubit.state.copyWith(
          entitlements: () => plusTrial,
          effect: PlansEffect.purchased,
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('Get more away viewing'), findsNothing);
      expect(find.textContaining('all set'), findsOneWidget);
      expect(find.text('×2'), findsNothing);
      await tester.pumpAndSettle(const Duration(seconds: 5));
    });

    testWidgets('a computer: Finish in your browser while Checkout is open', (
      tester,
    ) async {
      final (cubit, _) = await openSheet(
        tester,
        plansState(store: PurchaseStore.stripe, checkout: PlanProducts.topup10),
      );
      expect(find.text('Finish in your browser'), findsOneWidget);
      await tester.tap(find.byKey(const Key('plans.getMore.plus')));
      expect(cubit.bought, isEmpty, reason: 'one purchase at a time');
      await tester.tap(find.byKey(const Key('plans.checkout.refresh')));
      expect(cubit.refreshes, 1);
    });

    testWidgets('signed out: Sign in, nothing bought', (tester) async {
      final (cubit, result) = await openSheet(
        tester,
        plansState(signedIn: false),
      );
      expect(find.byKey(const Key('plans.getMore.signIn')), findsOneWidget);
      unawaited(result());
      expect(cubit.bought, isEmpty);
    });
  });
}
