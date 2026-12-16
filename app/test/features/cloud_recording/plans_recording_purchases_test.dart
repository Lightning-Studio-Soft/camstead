import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/cloud_recording/data/plans_recording_purchases.dart';
import 'package:camstead/features/cloud_recording/domain/recording_cloud.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../account/account_fakes.dart';
import '../plans/plans_fakes.dart';

const tier = 'recording.tier.349';

/// Lets the store's stream and the cloud's answers run.
Future<void> settle() async {
  for (var i = 0; i < 5; i++) {
    await Future<void>.delayed(Duration.zero);
  }
}

void main() {
  late FakePlansRepository repo;
  late FakePlanPurchases store;
  late PlansCubit plans;
  late PlansRecordingPurchases purchases;

  setUp(() async {
    repo = FakePlansRepository();
    store = FakePlanPurchases();
    plans = PlansCubit(
      repository: repo,
      purchases: store,
      account: SeededAccount(AccountState(loaded: true, account: sam)),
    );
    await plans.start();
    purchases = PlansRecordingPurchases(plans);
  });

  tearDown(() => plans.close());

  test(
    'a tier goes through the store, then the cloud, for the account',
    () async {
      final result = purchases.switchTo(tier);
      await settle();
      expect(store.buys.single.$1, tier);
      expect(
        store.buys.single.$2,
        sam.id,
        reason: 'the account id rides along',
      );
      store.report([applePurchase(tier)]);
      final r = await result;
      expect(r.valueOrNull?.completed, isTrue);
      expect(repo.submitted.single.$1.productId, tier);
      expect(
        store.finished,
        hasLength(1),
        reason: 'finished once the cloud has it',
      );
    },
  );

  test('the plan page thanks for it; no screen under it does too', () async {
    final claims = <bool>[];
    final sub = plans.stream
        .where((s) => s.effect != null)
        .listen((s) => claims.add(plans.claimEffect(s.effectId)));
    final result = purchases.switchTo(tier);
    await settle();
    store.report([applePurchase(tier)]);
    await result;
    await settle();
    expect(claims, [false]);
    await sub.cancel();
    expect(plans.claimEffect(plans.state.effectId + 1), isTrue);
  });

  test('a cancelled sheet leaves the plan waiting', () async {
    final result = purchases.switchTo(tier);
    await settle();
    store.report([
      const StorePurchase(
        productId: tier,
        store: PurchaseStore.appStore,
        status: StorePurchaseStatus.canceled,
      ),
    ]);
    final r = await result;
    expect(r.valueOrNull?.completed, isFalse);
    expect(repo.submitted, isEmpty);
  });

  test('a payment waiting for approval is not done yet', () async {
    final result = purchases.switchTo(tier);
    await settle();
    store.report([applePurchase(tier, status: StorePurchaseStatus.pending)]);
    expect((await result).valueOrNull?.completed, isFalse);
  });

  test('the cloud refusing it is a failure', () async {
    repo.onSubmit = (_, _) => Err(cloudFailure('bad_request', 400));
    final result = purchases.switchTo(tier);
    await settle();
    store.report([applePurchase(tier)]);
    final r = await result;
    expect(r.failureOrNull?.code, 'bad_request');
  });

  test('the store sheet not opening is a failure', () async {
    store.opens = false;
    final r = await purchases.switchTo(tier);
    expect(r.failureOrNull?.code, 'store');
  });

  test('signed out asks to sign in first', () async {
    final out = PlansCubit(
      repository: repo,
      purchases: store,
      account: SeededAccount(const AccountState(loaded: true)),
    );
    await out.start();
    final r = await PlansRecordingPurchases(out).switchTo(tier);
    expect(r.failureOrNull?.code, RecordingErrors.signedOut);
    expect(store.buys, isEmpty);
    await out.close();
  });
}
