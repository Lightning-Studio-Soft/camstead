import 'dart:async';
import 'dart:math' as math;

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/features/plans/domain/browser_checkout.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:camstead/features/plans/domain/purchases.dart';
import 'package:flutter/widgets.dart';
import 'package:intl/intl.dart';

/// Buying on a computer (ADR 0110): Stripe Checkout and the Customer
/// Portal in the browser. The cloud makes the pages and hears from Stripe;
/// `PlansCubit` asks it again each time the app comes back ([returns]):
/// a `camstead://plans` link from mycamstead.com/plus/done, or the window
/// regaining focus.
class StripePlanPurchases implements PlanPurchases, BrowserCheckout {
  StripePlanPurchases({
    required Stream<Uri> Function() links,
    Future<Result<StripePrices>> Function()? fetchPrices,
    Stream<void> Function()? focus,
    Future<bool> Function(Uri url)? open,
  }) : _links = links,
       _fetchPrices = fetchPrices,
       _focus = focus ?? _resumes,
       _open = open ?? Links.openExternal;

  /// camstead:// links as they arrive (`IncomingLinks.taken`), read when
  /// [returns] gets its first listener.
  final Stream<Uri> Function() _links;
  final Future<Result<StripePrices>> Function()? _fetchPrices;
  final Stream<void> Function() _focus;
  final Future<bool> Function(Uri url) _open;

  late final _returns = StreamController<CheckoutReturn>.broadcast(
    onListen: _listen,
    onCancel: _stop,
  );
  final _subs = <StreamSubscription<Object?>>[];

  @override
  PurchaseStore get store => PurchaseStore.stripe;

  @override
  Future<bool> available() async => true;

  /// Active prices from the cloud (`GET /v1/plans/stripe/prices`), falling
  /// back to [StripeCatalogue.usCents] when offline or unset.
  @override
  Future<Map<String, StoreProduct>> products(Set<String> ids) async {
    var currency = StripeCatalogue.currency;
    var amounts = StripeCatalogue.usCents;
    if (_fetchPrices case final fetch?) {
      final remote = await fetch();
      if (remote case Ok(:final value) when value.prices.isNotEmpty) {
        currency = value.currency;
        amounts = value.prices;
      }
    }
    final format = NumberFormat.simpleCurrency(name: currency);
    final digits = format.decimalDigits ?? 2;
    final unit = digits <= 0 ? 1.0 : math.pow(10, digits).toDouble();
    return {
      for (final id in ids)
        if (StripeCatalogue.sells(id))
          if (amounts[id] case final minor?)
            id: StoreProduct(
              id: id,
              price: format.format(minor / unit),
              rawPrice: minor / unit,
              currencyCode: currency,
            ),
    };
  }

  /// Nothing: Stripe tells the cloud, not the app.
  @override
  Stream<List<StorePurchase>> get updates => const Stream.empty();

  /// Not used: `PlansCubit` opens Checkout itself, with the cloud's page.
  @override
  Future<bool> buy(
    String productId, {
    required String accountId,
    String? replacing,
  }) async => false;

  /// Nothing to restore: a Stripe purchase stays with its account.
  @override
  Future<void> restore() async {}

  @override
  Future<void> finish(StorePurchase purchase) async {}

  @override
  Future<bool> openPage(Uri url) => _open(url);

  @override
  Stream<CheckoutReturn> get returns => _returns.stream;

  void _listen() {
    _subs
      ..add(_focus().listen((_) => _returns.add(CheckoutReturn.focus)))
      ..add(
        _links().listen((uri) {
          if (CheckoutReturn.fromLink(uri) case final r?) _returns.add(r);
        }),
      );
  }

  Future<void> _stop() async {
    final subs = [..._subs];
    _subs.clear();
    for (final s in subs) {
      await s.cancel();
    }
  }

  /// The app resuming: on a computer, its window coming forward (Flutter
  /// reports focus as `resumed`, its loss as `inactive`).
  static Stream<void> _resumes() {
    AppLifecycleListener? listener;
    late final StreamController<void> c;
    c = StreamController<void>(
      onListen: () =>
          listener = AppLifecycleListener(onResume: () => c.add(null)),
      onCancel: () => listener?.dispose(),
    );
    return c.stream;
  }
}
