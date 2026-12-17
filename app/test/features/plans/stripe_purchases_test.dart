import 'dart:async';
import 'dart:io';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/links/incoming_links.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/plans/data/stripe_plan_purchases.dart';
import 'package:camstead/features/plans/domain/browser_checkout.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:camstead/features/plans/domain/purchases.dart';
import 'package:flutter_test/flutter_test.dart';

import 'plans_fakes.dart';

/// Stripe on a computer (ADR 0110): what it sells and at what price, the
/// app coming back from the browser, and the contract's fixtures.
/// Approved, in no store yet (ADR 0123).
const Set<String> aiMax = {PlanProducts.aiMaxMonthly, PlanProducts.aiMaxYearly};

void main() {
  group('StripePlanPurchases', () {
    late StreamController<Uri> links;
    late StreamController<void> focus;
    late List<Uri> opened;
    late StripePlanPurchases stripe;

    setUp(() {
      links = StreamController<Uri>.broadcast();
      focus = StreamController<void>.broadcast();
      opened = [];
      stripe = StripePlanPurchases(
        links: () => links.stream,
        focus: () => focus.stream,
        open: (u) async {
          opened.add(u);
          return true;
        },
      );
    });

    test('sells the catalogue at its US prices, no recording tiers', () async {
      expect(stripe.store, PurchaseStore.stripe);
      expect(await stripe.available(), isTrue);
      final p = await stripe.products({
        ...PlanProducts.all,
        'recording.tier.129',
      });
      expect(p.keys.toSet(), PlanProducts.all);
      expect(p[PlanProducts.plusMonthly]?.price, r'$2.49');
      expect(p[PlanProducts.lifetimeFounder]?.price, r'$59.99');
      expect(p[PlanProducts.topup10]?.currencyCode, 'USD');
      expect(p[PlanProducts.extra100]?.rawPrice, 9.99);
    });

    test('uses remote cloud prices and falls back when unavailable', () async {
      final remote = StripePlanPurchases(
        links: () => links.stream,
        fetchPrices: () async => const Ok(
          StripePrices(
            currency: 'EUR',
            prices: {
              PlanProducts.plusMonthly: 299,
              PlanProducts.plusYearly: 2499,
            },
          ),
        ),
      );
      final p = await remote.products(PlanProducts.all);
      expect(p.keys.toSet(), {
        PlanProducts.plusMonthly,
        PlanProducts.plusYearly,
      });
      expect(p[PlanProducts.plusMonthly]?.currencyCode, 'EUR');
      expect(p[PlanProducts.plusMonthly]?.rawPrice, 2.99);

      final offline = StripePlanPurchases(
        links: () => links.stream,
        fetchPrices: () async =>
            const Err(AppFailure(FailureKind.offline, status: 502)),
      );
      final fallback = await offline.products(PlanProducts.all);
      expect(fallback[PlanProducts.plusMonthly]?.price, r'$2.49');
    });

    test('nothing from the store: no updates, no restore, no sheet', () async {
      expect(await stripe.updates.isEmpty, isTrue);
      expect(
        await stripe.buy(PlanProducts.plusMonthly, accountId: 'a'),
        isFalse,
      );
      await stripe.restore();
    });

    test('opens pages in the browser', () async {
      final url = Uri.parse('https://checkout.stripe.com/c/pay/cs_test_1');
      expect(await stripe.openPage(url), isTrue);
      expect(opened, [url]);
    });

    test('comes back on focus and on camstead://plans links only', () async {
      final got = <CheckoutReturn>[];
      final sub = stripe.returns.listen(got.add);
      focus.add(null);
      links
        ..add(Uri.parse('camstead://plans'))
        ..add(Uri.parse('camstead://plans?checkout=canceled'))
        ..add(Uri.parse('camstead://pair?v=1&c=1'));
      await Future<void>.delayed(Duration.zero);
      expect(got, [
        CheckoutReturn.focus,
        CheckoutReturn.link,
        CheckoutReturn.canceled,
      ]);
      await sub.cancel();
      expect(links.hasListener, isFalse, reason: 'let go when unheard');
    });
  });

  group('links back from mycamstead.com', () {
    test('camstead://plans opens Settings → Plus', () {
      expect(
        IncomingLinks.routeFor(Uri.parse('camstead://plans')),
        AppRoutes.plus,
      );
      expect(
        IncomingLinks.routeFor(Uri.parse('camstead://plans?checkout=canceled')),
        AppRoutes.plus,
      );
    });

    test('a link taken is heard by an open screen too', () async {
      final source = StreamController<Uri>();
      final opened = <String>[];
      final incoming = IncomingLinks(links: source.stream, open: opened.add)
        ..start();
      final taken = <Uri>[];
      final sub = incoming.taken.listen(taken.add);
      source
        ..add(Uri.parse('camstead://plans'))
        ..add(Uri.parse('camstead://nothing'));
      await Future<void>.delayed(Duration.zero);
      expect(opened, [AppRoutes.plus]);
      expect(taken, [Uri.parse('camstead://plans')]);
      await sub.cancel();
      await incoming.dispose();
      await source.close();
    });

    test('what each link means to a Checkout', () {
      expect(
        CheckoutReturn.fromLink(Uri.parse('camstead://plans')),
        CheckoutReturn.link,
      );
      expect(
        CheckoutReturn.fromLink(
          Uri.parse('camstead://plans?checkout=canceled'),
        ),
        CheckoutReturn.canceled,
      );
      expect(CheckoutReturn.fromLink(Uri.parse('camstead://pair')), isNull);
      expect(
        CheckoutReturn.fromLink(Uri.parse('https://mycamstead.com/plus')),
        isNull,
      );
    });

    test('the site links back with exactly these', () {
      String page(String p) => File('../site/$p').readAsStringSync();
      expect(page('plus/done.html'), contains('href="camstead://plans"'));
      expect(
        page('plus/canceled.html'),
        contains('href="camstead://plans?checkout=canceled"'),
      );
    });
  });

  group('the platform', () {
    test('computers buy through Stripe, phones through their store', () {
      for (final os in AppOs.values) {
        final caps = PlatformCaps(os);
        expect(caps.stripeCheckout, caps.desktop, reason: os.name);
        expect(caps.storePurchases, caps.mobile, reason: os.name);
      }
      expect(
        const PlatformCaps(AppOs.linux, native: false).stripeCheckout,
        isFalse,
        reason: 'host tests have no browser',
      );
    });
  });

  group('contracts/purchases.md → Stripe', () {
    test("the catalogue is the contract's table, at its prices", () {
      final md = File('../contracts/purchases.md').readAsStringSync();
      final start = md.indexOf('### Products in Stripe');
      final table = md.substring(start, md.indexOf('###', start + 4));
      final prices = <String, int>{};
      final notYet = <String>{};
      for (final row in table.split('\n').where((l) => l.startsWith('| `'))) {
        final cells = row.split('|').map((c) => c.trim()).toList();
        // `relay.extra.25` / `.50` / `.100`, $2.49 / $4.99 / $9.99
        final ids = RegExp('`([^`]+)`').allMatches(cells[1]).map((m) => m[1]!);
        final base = ids.first;
        final all = [
          base,
          for (final s in ids.skip(1))
            base.substring(0, base.lastIndexOf('.')) + s,
        ];
        final cents = RegExp(r'\$(\d+)\.(\d\d)')
            .allMatches(cells[3])
            .map((m) => int.parse(m[1]!) * 100 + int.parse(m[2]!))
            .toList();
        expect(cents, hasLength(all.length), reason: row);
        // A product approved but not in Stripe yet isn't sold.
        if (cells[1].contains('not in Stripe yet')) {
          notYet.addAll(all);
          continue;
        }
        for (var i = 0; i < all.length; i++) {
          prices[all[i]] = cents[i];
        }
      }
      expect(prices, StripeCatalogue.usCents);
      expect(notYet, isEmpty);
    });

    // ADR 0123: Stripe has had it since 2026-12-16.
    test('Cloud AI Max is sold, from the cloud or offline', () async {
      Future<Set<String>> sold(
        Future<Result<StripePrices>> Function() f,
      ) async => (await StripePlanPurchases(
        links: () => const Stream.empty(),
        focus: () => const Stream.empty(),
        open: (_) async => true,
        fetchPrices: f,
      ).products(aiMax)).keys.toSet();
      expect(
        await sold(
          () async =>
              Ok(StripePrices.fromJson(plansFixture('stripe_prices.json'))),
        ),
        aiMax,
      );
      expect(
        await sold(
          () async => const Err(AppFailure(FailureKind.offline, status: 502)),
        ),
        aiMax,
      );
    });

    test('the requests and answers read as the fixtures', () {
      expect(
        const StripeCheckoutRequest(PlanProducts.plusMonthly).toJson(),
        plansFixture('stripe_checkout_request.json'),
      );
      for (final name in [
        'stripe_checkout.json',
        'stripe_checkout_portal.json',
      ]) {
        final f = plansFixture(name);
        expect(StripeUrl.fromJson(f).url.toString(), f['url'], reason: name);
      }
      final prices = StripePrices.fromJson(plansFixture('stripe_prices.json'));
      expect(prices.currency, StripeCatalogue.currency);
      expect(prices.prices, StripeCatalogue.usCents);
    });
  });
}
