import 'dart:convert';
import 'dart:io';

import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:flutter_test/flutter_test.dart';

/// A plans fixture (contracts/fixtures/plans), shared with the cloud.
Map<String, dynamic> _fixture(String name) =>
    jsonDecode(File('../contracts/fixtures/plans/$name').readAsStringSync())
        as Map<String, dynamic>;

void main() {
  test('the free fixture is Entitlements.free', () {
    final e = Entitlements.fromJson(_fixture('entitlements_free.json'));
    expect(e, Entitlements.free);
    expect(e.isPaid, isFalse);
    expect(e.store, isNull);
    expect((e.productId, e.graceUntil), (null, null));
  });

  test('Plus reads its relay, features and period', () {
    final e = Entitlements.fromJson(_fixture('entitlements_plus.json'));
    expect(e.plan, Plan.plus);
    expect(e.store, PlanStore.apple);
    expect(e.renews, isTrue);
    expect(e.expiresAt, DateTime.utc(2026, 11, 12, 16));
    expect(e.relay.monthlyBytes, 20000000000);
    expect(e.relay.topupBytes, 10000000000);
    expect(e.features.hubBackup, isTrue);
    expect(e.features.alertHistoryDays, 30);
    expect(e.isPaid, isTrue);
    expect(e.productId, 'plus.monthly');
    expect(e.graceUntil, isNull);
  });

  test('a plan on hold, expired or refunded works like free', () {
    final json = _fixture('entitlements_plus.json');
    for (final (state, paid) in [
      ('trial', true),
      ('grace', true),
      ('hold', false),
      ('expired', false),
      ('refunded', false),
    ]) {
      final e = Entitlements.fromJson({...json, 'state': state});
      expect(e.isPaid, paid, reason: state);
    }
  });

  test('grace: the product and when the store stops retrying', () {
    final e = Entitlements.fromJson(_fixture('entitlements_grace.json'));
    expect(e.state, PlanState.grace);
    expect(e.productId, 'plus.yearly');
    expect(e.expiresAt, DateTime.utc(2026, 10, 10, 8));
    expect(e.graceUntil, DateTime.utc(2026, 10, 26, 8));
    expect(e.isPaid, isTrue);
  });

  test('every fixture names its product; Lifetime has no grace', () {
    expect(
      Entitlements.fromJson(_fixture('entitlements_lifetime.json')).productId,
      'plus.lifetime',
    );
    expect(
      Entitlements.fromJson(_fixture('entitlements_expired.json')).productId,
      'plus.monthly',
    );
  });

  test('bought with Stripe (ADR 0110): store stripe, the plan as usual', () {
    final e = Entitlements.fromJson(_fixture('entitlements_stripe.json'));
    expect(e.store, PlanStore.stripe);
    expect(e.plan, Plan.plus);
    expect(e.state, PlanState.trial);
    expect(e.isPaid, isTrue);
    expect(e.relay.extraBytes, 25000000000);
    expect(PlanStore.parse('stripe'), PlanStore.stripe);
  });

  test('a store this app does not know is null; the plan still shows', () {
    final e = Entitlements.fromJson({
      ..._fixture('entitlements_stripe.json'),
      'store': 'somewhere-new',
    });
    expect(e.store, isNull);
    expect((e.plan, e.isPaid), (Plan.plus, true));
  });

  test('an older cloud without productId and graceUntil: null', () {
    final json = _fixture('entitlements_grace.json')
      ..remove('productId')
      ..remove('graceUntil');
    final e = Entitlements.fromJson(json);
    expect((e.productId, e.graceUntil), (null, null));
    expect(e.state, PlanState.grace);
  });
}
