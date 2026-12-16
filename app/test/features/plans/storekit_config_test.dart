import 'dart:convert';
import 'dart:io';

import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:flutter_test/flutter_test.dart';

/// `ios/Runner/Camstead.storekit` (local StoreKit testing in Xcode) sells
/// exactly the catalogue, at ADR 0016's prices, in the store setup
/// contracts/purchases.md describes.
void main() {
  final config = jsonDecode(
    File('ios/Runner/Camstead.storekit').readAsStringSync(),
  ) as Map<String, dynamic>;
  final products = (config['products'] as List).cast<Map<String, dynamic>>();
  final groups = (config['subscriptionGroups'] as List)
      .cast<Map<String, dynamic>>();
  Map<String, dynamic> group(String name) =>
      groups.singleWhere((g) => g['name'] == name);
  List<Map<String, dynamic>> subs(String name) =>
      (group(name)['subscriptions'] as List).cast<Map<String, dynamic>>();
  Map<String, dynamic> sub(String group, String id) =>
      subs(group).singleWhere((s) => s['productID'] == id);

  // The owner, 2026-12-14: Lifetime lasts as long as the cloud runs, so no
  // plan copy promises more, here or in what the stores are given.
  test('no plan copy promises forever', () {
    final promise = RegExp(
      r'for good|forever|yours for|for life\b',
      caseSensitive: false,
    );
    for (final path in [
      'ios/Runner/Camstead.storekit',
      'lib/l10n/fragments/plans_en.arb',
      '../cloud/infra/stores/asc_plans.sh',
      '../cloud/infra/stores/play_plans.sh',
      '../cloud/infra/stores/stripe_plans.sh',
    ]) {
      expect(File(path).readAsStringSync(), isNot(contains(promise)));
    }
  });

  test('every product of the catalogue, and nothing else', () {
    final ids = {
      for (final p in products) p['productID'],
      for (final g in groups)
        for (final s in g['subscriptions'] as List) (s as Map)['productID'],
    };
    expect(ids, PlanProducts.all);
  });

  test('one-time products: Lifetime Plus and the top-up', () {
    String type(String id) =>
        products.singleWhere((p) => p['productID'] == id)['type'] as String;
    String price(String id) =>
        products.singleWhere((p) => p['productID'] == id)['displayPrice']
            as String;
    expect(type(PlanProducts.lifetime), 'NonConsumable');
    expect(type(PlanProducts.lifetimeFounder), 'NonConsumable');
    expect(type(PlanProducts.topup10), 'Consumable');
    expect(price(PlanProducts.lifetime), '79.99');
    expect(price(PlanProducts.lifetimeFounder), '59.99');
    expect(price(PlanProducts.topup10), '0.99');
  });

  test('Plus: monthly with its free month and yearly, one level', () {
    final monthly = sub('Plus', PlanProducts.plusMonthly);
    final yearly = sub('Plus', PlanProducts.plusYearly);
    expect(monthly['displayPrice'], '2.49');
    expect(monthly['recurringSubscriptionPeriod'], 'P1M');
    expect(monthly['introductoryOffer'], containsPair('paymentMode', 'free'));
    expect(
      monthly['introductoryOffer'],
      containsPair('subscriptionPeriod', 'P1M'),
    );
    expect(yearly['displayPrice'], '19.99');
    expect(yearly['recurringSubscriptionPeriod'], 'P1Y');
    expect(yearly['groupNumber'], monthly['groupNumber']);
  });

  test('the cloud bundles rank above Plus in its group, no free month', () {
    int level(String id) => sub('Plus', id)['groupNumber'] as int;
    expect(level(PlanProducts.aiMaxMonthly), 1);
    expect(level(PlanProducts.aiMonthly), 2);
    expect(level(PlanProducts.unlimited180Yearly), 3);
    expect(level(PlanProducts.unlimited30Monthly), 4);
    expect(level(PlanProducts.plusMonthly), 5);
    for (final id in PlanProducts.bundles) {
      final s = sub('Plus', id);
      expect(s['introductoryOffer'], isNull, reason: id);
      expect(
        s['recurringSubscriptionPeriod'],
        id.endsWith('.yearly') ? 'P1Y' : 'P1M',
        reason: id,
      );
      expect(
        level(id),
        level(
          PlanProducts.bundle(
            PlanProducts.tierOf(id)!,
            yearly: !id.endsWith('.yearly'),
          ),
        ),
      );
    }
    expect(
      [for (final id in PlanProducts.bundles) sub('Plus', id)['displayPrice']],
      [
        ...['4.99', '49.99', '9.99', '99.99'],
        ...['14.99', '149.99', '24.99', '249.99'],
      ],
    );
  });

  test('Extra relay: 100 GB ranks above 50 above 25', () {
    int level(String id) => sub('Extra relay', id)['groupNumber'] as int;
    expect(level(PlanProducts.extra100), lessThan(level(PlanProducts.extra50)));
    expect(level(PlanProducts.extra50), lessThan(level(PlanProducts.extra25)));
    expect(
      [
        for (final id in PlanProducts.extras)
          sub('Extra relay', id)['displayPrice'],
      ],
      ['2.49', '4.99', '9.99'],
    );
  });

  test('Family Sharing is off everywhere', () {
    for (final p in [
      ...products,
      for (final g in groups) ...(g['subscriptions'] as List),
    ]) {
      expect(
        (p as Map)['familyShareable'],
        isFalse,
        reason: '${p['productID']}',
      );
    }
  });
}
