import 'dart:async';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/account/presentation/cubit/terms_cubit.dart';
import 'package:camstead/features/plans/domain/browser_checkout.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:camstead/features/plans/domain/plans_repository.dart';
import 'package:camstead/features/plans/domain/purchases.dart';
import 'package:camstead/features/plans/domain/recording_examples.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// One-shot outcomes the plan screens word (a toast, a sheet).
enum PlansEffect {
  /// The cloud confirmed a purchase.
  purchased,

  /// "Restore purchases" found and confirmed some.
  restored,
  nothingToRestore,

  /// The store, or Play's payment, is still waiting: nothing to do yet.
  pending,

  /// The purchase belongs to another account: offer "Move here".
  otherAccount,

  /// A purchase was moved to this account.
  moved,

  /// Buying and restoring need a signed-in account.
  signInFirst,

  /// The store or the cloud failed ([PlansState.failure] says which).
  failed,

  // Stripe on a computer (ADR 0110).

  /// `409 plan_elsewhere`: it renews in the App Store or Google Play
  /// (the entitlements' `store` says which); change it there.
  planElsewhere,

  /// `409 conflict`: it renews through Stripe already, or Lifetime Plus is
  /// held; Manage changes it.
  alreadyYours,

  /// Not sold through Stripe here: Stripe isn't set up (502), a
  /// self-hosted helper (404), or a product Stripe doesn't sell.
  notSold,

  /// Refresh while a Checkout is open: the cloud doesn't show it yet.
  notYet,

  /// Refresh found the plan as the cloud has it.
  refreshed,

  /// The portal answered 404: nothing bought through Stripe yet.
  nothingToManage,
}

class PlansState extends Equatable {
  const PlansState({
    this.loaded = false,
    this.signedIn = false,
    this.entitlements,
    this.entitlementsFailed = false,
    this.offer = PlanOffer.regular,
    this.products = const {},
    this.storeAvailable = false,
    this.store,
    this.busy,
    this.restoring = false,
    this.toMove,
    this.restoredCount = 0,
    this.checkout,
    this.refreshing = false,
    this.portalOpening = false,
    this.noPortal = false,
    this.stripeBought = false,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  final bool loaded;
  final bool signedIn;

  /// What the cloud says this account has; null signed out or not loaded.
  final Entitlements? entitlements;
  final bool entitlementsFailed;

  /// Which Lifetime Plus is on sale (Founder or regular).
  final PlanOffer offer;

  /// What this device's store sells, by our id (localized prices; on a
  /// computer, Stripe's US prices).
  final Map<String, StoreProduct> products;
  final bool storeAvailable;

  /// Where this device buys: the App Store, Play, or Stripe (computers).
  final PurchaseStore? store;

  /// The product whose purchase is under way.
  final String? busy;
  final bool restoring;

  /// A purchase that belongs to another account, waiting for "Move here".
  final StorePurchase? toMove;

  /// Purchases the last restore confirmed.
  final int restoredCount;

  /// The product whose Stripe Checkout is open in the browser, until the
  /// cloud shows it bought, or Cancel.
  final String? checkout;

  /// Refresh (computers' Restore) is asking the cloud.
  final bool refreshing;

  /// Manage is opening the Customer Portal.
  final bool portalOpening;

  /// The portal said there's nothing bought through Stripe (404).
  final bool noPortal;

  /// A Checkout went through since the app opened.
  final bool stripeBought;
  final AppFailure? failure;
  final PlansEffect? effect;
  final int effectId;

  /// What the screens show: the cloud's word, free until it has spoken.
  Entitlements get shown => entitlements ?? Entitlements.free;

  /// The Lifetime Plus product on sale.
  String get lifetimeId => offer.lifetimeProductId;

  /// Extra relay bought now (by its monthly bytes), if any.
  String? get currentExtra =>
      shown.isPaidExtra ? PlanProducts.extraFor(shown.relay.extraBytes) : null;

  /// This device buys through Stripe Checkout (a computer).
  bool get stripe => store == PurchaseStore.stripe;

  /// A purchase is under way, here or in the browser.
  bool get buying => busy != null || checkout != null;

  /// Manage (the Customer Portal) has something to show: an account with a
  /// Stripe customer or purchase, or a Checkout done since the app opened,
  /// until the portal says 404.
  bool get canManage =>
      stripe && signedIn && !noPortal && (shown.stripeCustomer || stripeBought);

  /// The store Plus renews in, when it isn't this device's: switching
  /// here would pay twice (a phone) or be refused (`plan_elsewhere`).
  PlanStore? get renewsElsewhere {
    final e = shown;
    if (e.plan != Plan.plus || !e.isPaid || !e.renews) return null;
    final here = switch (store) {
      PurchaseStore.appStore => PlanStore.apple,
      PurchaseStore.googlePlay => PlanStore.google,
      PurchaseStore.stripe => PlanStore.stripe,
      null => null,
    };
    return e.store != null && e.store != here ? e.store : null;
  }

  /// The store sells Cloud AI Max (ADR 0123): it answered with its products.
  bool get sellsAiMax =>
      products.containsKey(PlanProducts.aiMaxMonthly) ||
      products.containsKey(PlanProducts.aiMaxYearly);

  PlansState copyWith({
    bool? loaded,
    bool? signedIn,
    Entitlements? Function()? entitlements,
    bool? entitlementsFailed,
    PlanOffer? offer,
    Map<String, StoreProduct>? products,
    bool? storeAvailable,
    String? Function()? busy,
    bool? restoring,
    StorePurchase? Function()? toMove,
    int? restoredCount,
    String? Function()? checkout,
    bool? refreshing,
    bool? portalOpening,
    bool? noPortal,
    bool? stripeBought,
    AppFailure? Function()? failure,
    PlansEffect? effect,
  }) => PlansState(
    loaded: loaded ?? this.loaded,
    signedIn: signedIn ?? this.signedIn,
    entitlements: entitlements == null ? this.entitlements : entitlements(),
    entitlementsFailed: entitlementsFailed ?? this.entitlementsFailed,
    offer: offer ?? this.offer,
    products: products ?? this.products,
    storeAvailable: storeAvailable ?? this.storeAvailable,
    store: store,
    busy: busy == null ? this.busy : busy(),
    restoring: restoring ?? this.restoring,
    toMove: toMove == null ? this.toMove : toMove(),
    restoredCount: restoredCount ?? this.restoredCount,
    checkout: checkout == null ? this.checkout : checkout(),
    refreshing: refreshing ?? this.refreshing,
    portalOpening: portalOpening ?? this.portalOpening,
    noPortal: noPortal ?? this.noPortal,
    stripeBought: stripeBought ?? this.stripeBought,
    failure: failure == null ? this.failure : failure(),
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    loaded,
    signedIn,
    entitlements,
    entitlementsFailed,
    offer,
    products,
    storeAvailable,
    store,
    busy,
    restoring,
    toMove,
    restoredCount,
    checkout,
    refreshing,
    portalOpening,
    noPortal,
    stripeBought,
    failure,
    effect,
    effectId,
  ];
}

extension on Entitlements {
  bool get isPaidExtra => relay.extraBytes > 0;
}

/// Failure codes the plan screens word for Stripe (ADR 0110).
abstract final class PlansCodes {
  /// The browser didn't open the Stripe page.
  static const browser = 'browser';

  /// Not sold through Stripe here ([PlansEffect.notSold]).
  static const notSold = 'not_sold';
}

/// Plus, Lifetime Plus and relay (ADR 0016): what the account has (the
/// cloud's entitlements), what the store sells, buying and restoring.
///
/// Everything bought goes to the cloud, which checks it with the store; the
/// store's transaction is finished only once the cloud has it (or refused
/// it for good), so an interrupted purchase comes back on the next launch.
/// Nothing is granted here.
///
/// On a computer the store is Stripe Checkout in the browser (ADR 0110):
/// [buy] asks the cloud for the page and opens it, then waits
/// ([PlansState.checkout]) until the cloud shows it bought. Each time the
/// app comes back ([BrowserCheckout.returns]: a `camstead://plans` link,
/// the window's focus) or Refresh is pressed, it asks the cloud again.
class PlansCubit extends Cubit<PlansState> {
  PlansCubit({
    required PlansRepository repository,
    required PlanPurchases purchases,
    required AccountCubit account,
    List<Duration>? linkRetries,
    this.agreeFirst = agreeToTermsFirst,
  }) : _repo = repository,
       _purchases = purchases,
       _account = account,
       _linkRetries = linkRetries ?? _defaultLinkRetries,
       super(PlansState(store: purchases.store));

  final PlansRepository _repo;
  final PlanPurchases _purchases;
  final AccountCubit _account;

  /// Before a purchase (a store's sheet or Stripe Checkout): the terms,
  /// when the account hasn't agreed to the version in force.
  final Future<bool> Function() agreeFirst;

  /// After the done page's link, Stripe's webhook may still be on its way
  /// to the cloud: asked again after each of these.
  final List<Duration> _linkRetries;
  static const _defaultLinkRetries = [
    Duration(seconds: 1),
    Duration(seconds: 2),
    Duration(seconds: 3),
    Duration(seconds: 5),
  ];

  StreamSubscription<List<StorePurchase>>? _updates;
  StreamSubscription<String?>? _accountChanges;
  StreamSubscription<CheckoutReturn>? _returns;

  /// Purchases go to the cloud one at a time, in the order the store sent
  /// them.
  Future<void> _queue = Future.value();

  /// Purchases the cloud hasn't confirmed (offline, a server error): sent
  /// again on the next [load].
  final _unconfirmed = <String, StorePurchase>{};

  /// Products the person asked for here and hasn't been thanked for. The
  /// store also sends renewals, and sends one purchase more than once
  /// (StoreKit answers it, then repeats it in its updates): only these get
  /// a thank-you, and one each.
  final _asked = <String>{};
  String? _askedBy;

  /// Purchases whose outcome was already said ([_key]).
  final _said = <String>{};

  /// The last effect a screen worded ([claimEffect]).
  int _claimed = 0;

  /// A flow that buys through this cubit words the outcome itself (cloud
  /// recording's plan page): no screen under it does too.
  bool wordedElsewhere = false;
  var _restoring = false;

  /// What this restore confirmed, counted once each.
  final _restored = <String>{};
  AppFailure? _restoreFailure;

  /// The entitlements when the open Checkout started.
  Entitlements _beforeCheckout = Entitlements.free;

  String? get _accountId => _account.state.account?.id;

  /// Stripe Checkout in the browser, on a computer.
  BrowserCheckout? get _browser => switch (_purchases) {
    final BrowserCheckout b => b,
    _ => null,
  };

  /// Listens to the store (interrupted purchases, renewals) and the
  /// account, then loads. Safe to call again.
  Future<void> start() async {
    if (_updates == null) {
      _askedBy = _accountId;
      _updates = _purchases.updates.listen(_onUpdates);
      _accountChanges = _account.stream
          .map((s) => s.account?.id)
          .distinct()
          .listen((id) {
            // What another account asked for isn't this one's.
            if (id != _askedBy) {
              _askedBy = id;
              _asked.clear();
              _said.clear();
            }
            // Another account: what the last one bought through Stripe
            // isn't its own.
            if (!isClosed && state.stripe) {
              emit(
                state.copyWith(
                  checkout: () => null,
                  noPortal: false,
                  stripeBought: false,
                ),
              );
            }
            unawaited(load());
          });
    }
    await load();
  }

  /// The account's entitlements, the offer and the store's products.
  Future<void> load() async {
    final accountId = _accountId;
    final results = await (
      accountId == null
          ? Future<Result<Entitlements>?>.value()
          : _repo.entitlements(),
      _repo.offer(),
      _purchases.available(),
    ).wait;
    if (isClosed) return;
    final (entitlements, offer, available) = results;
    var products = state.products;
    if (available && products.isEmpty) {
      // With the cloud recording examples' tiers, to show their price.
      products = await _purchases.products({
        ...PlanProducts.all,
        ...recordingExampleProducts(),
      });
      if (isClosed) return;
    }
    final signedIn = _accountId != null;
    final shown = !signedIn
        ? null
        : entitlements?.valueOrNull ?? state.entitlements;
    if (state.stripe) products = _stripeTrial(products, shown);
    emit(
      state.copyWith(
        loaded: true,
        signedIn: signedIn,
        entitlements: () => shown,
        entitlementsFailed: signedIn && !(entitlements?.isOk ?? false),
        offer: offer.valueOrNull ?? state.offer,
        products: products,
        storeAvailable: available,
      ),
    );
    if (signedIn && _unconfirmed.isNotEmpty) {
      for (final p in [..._unconfirmed.values]) {
        unawaited(_enqueue(() => _submit(p, restore: false, quiet: true)));
      }
    }
  }

  /// The entitlements alone, read again (the app came back in front): a plan
  /// bought on the website or another device.
  Future<void> reread() async {
    final id = _accountId;
    if (id == null || state.buying) return;
    final r = await _repo.entitlements();
    final e = r.valueOrNull;
    if (isClosed || e == null || id != _accountId) return;
    emit(
      state.copyWith(
        entitlements: () => e,
        entitlementsFailed: false,
        products: state.stripe ? _stripeTrial(state.products, e) : null,
      ),
    );
  }

  /// Stripe's free month goes to an account that never had Plus or
  /// Lifetime Plus (`Entitlements.trialEligible`).
  Map<String, StoreProduct> _stripeTrial(
    Map<String, StoreProduct> products,
    Entitlements? e,
  ) {
    final monthly = products[PlanProducts.plusMonthly];
    if (monthly == null) return products;
    final trial = e?.trialEligible ?? false;
    if (monthly.freeTrial == trial) return products;
    return {
      ...products,
      PlanProducts.plusMonthly: StoreProduct(
        id: monthly.id,
        price: monthly.price,
        title: monthly.title,
        rawPrice: monthly.rawPrice,
        currencyCode: monthly.currencyCode,
        freeTrial: trial,
      ),
    };
  }

  /// Opens the store's sheet for [productId], or on a computer Stripe
  /// Checkout in the browser. A store's outcome arrives from the store
  /// ([PlanPurchases.updates]); Stripe's from the cloud.
  Future<void> buy(String productId) async {
    final accountId = _accountId;
    if (accountId == null) {
      emit(state.copyWith(effect: PlansEffect.signInFirst));
      return;
    }
    if (state.buying || state.restoring || state.refreshing) return;
    if (!await agreeFirst() || isClosed) return;
    if (_browser case final browser?) {
      await _checkout(browser, productId);
      return;
    }
    _asked.add(productId);
    emit(state.copyWith(busy: () => productId, failure: () => null));
    final started = await _purchases.buy(
      productId,
      accountId: accountId,
      replacing: _replacing(productId),
    );
    if (isClosed || started) return;
    _asked.remove(productId);
    emit(
      state.copyWith(
        busy: () => null,
        failure: () => const AppFailure(FailureKind.unknown, code: 'store'),
        effect: PlansEffect.failed,
      ),
    );
  }

  /// The subscription [productId] replaces in its store group (Plus
  /// monthly ↔ yearly, an Extra relay size), as the cloud says it's held.
  String? _replacing(String productId) {
    final group = PlanProducts.group(productId);
    if (group == null) return null;
    final held = [
      if (state.shown.isPaid) ?state.shown.productId,
      ?state.currentExtra,
    ];
    return held
        .where((id) => id != productId && PlanProducts.group(id) == group)
        .firstOrNull;
  }

  // ---- Stripe (ADR 0110) ----------------------------------------------

  /// The cloud's Checkout page for [productId], opened in the browser; then
  /// "Finish in your browser" until the cloud shows it bought.
  Future<void> _checkout(BrowserCheckout browser, String productId) async {
    if (!StripeCatalogue.sells(productId)) {
      // Cloud recording tiers aren't in Stripe yet.
      emit(
        state.copyWith(
          failure: () => const AppFailure(
            FailureKind.unsupported,
            code: PlansCodes.notSold,
          ),
          effect: PlansEffect.notSold,
        ),
      );
      return;
    }
    emit(state.copyWith(busy: () => productId, failure: () => null));
    final r = await _repo.stripeCheckout(productId);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        _beforeCheckout = state.shown;
        _listenReturns(browser);
        final opened = await browser.openPage(value.url);
        if (isClosed) return;
        emit(
          opened
              ? state.copyWith(busy: () => null, checkout: () => productId)
              : state.copyWith(
                  busy: () => null,
                  failure: () => const AppFailure(
                    FailureKind.unknown,
                    code: PlansCodes.browser,
                  ),
                  effect: PlansEffect.failed,
                ),
        );
      case Err(:final failure):
        emit(
          state.copyWith(
            busy: () => null,
            failure: () => failure,
            effect: _checkoutEffect(failure),
          ),
        );
    }
  }

  static PlansEffect _checkoutEffect(AppFailure f) => switch (f) {
    AppFailure(code: 'plan_elsewhere') => PlansEffect.planElsewhere,
    AppFailure(code: 'conflict') => PlansEffect.alreadyYours,
    // Stripe isn't set up on this cloud, a self-hosted helper, a product
    // Stripe doesn't sell.
    AppFailure(status: 502 || 404 || 400) => PlansEffect.notSold,
    _ => PlansEffect.failed,
  };

  void _listenReturns(BrowserCheckout browser) =>
      _returns ??= browser.returns.listen((r) => unawaited(_onReturn(r)));

  /// The app came back from the browser.
  Future<void> _onReturn(CheckoutReturn r) async {
    final product = state.checkout;
    if (product == null) {
      // Back from the portal (its return page's link): what changed there.
      // The screens ask again on focus themselves.
      if (r != CheckoutReturn.focus) await load();
      return;
    }
    if (await _landed(product)) return;
    if (r == CheckoutReturn.link) {
      for (final wait in _linkRetries) {
        await Future<void>.delayed(wait);
        if (isClosed || state.checkout != product) return;
        if (await _landed(product)) return;
      }
    }
    if (isClosed) return;
    if (r == CheckoutReturn.canceled && state.checkout == product) {
      emit(state.copyWith(checkout: () => null));
    }
  }

  /// Asks the cloud; true once the open Checkout shows as bought (or it
  /// ended meanwhile).
  Future<bool> _landed(String product) async {
    final r = await _repo.entitlements();
    if (isClosed || state.checkout != product) return true;
    final e = r.valueOrNull;
    if (e == null) {
      emit(state.copyWith(entitlementsFailed: true));
      return false;
    }
    final landed = checkoutLanded(product, _beforeCheckout, e);
    emit(
      state.copyWith(
        entitlements: () => e,
        entitlementsFailed: false,
        products: _stripeTrial(state.products, e),
        checkout: landed ? () => null : null,
        stripeBought: landed ? true : null,
        noPortal: landed ? false : null,
        effect: landed ? PlansEffect.purchased : null,
      ),
    );
    return landed;
  }

  /// Refresh (a computer's Restore, and the Checkout card's): asks the
  /// cloud what the account has now.
  Future<void> refresh() async {
    if (_accountId == null) {
      emit(state.copyWith(effect: PlansEffect.signInFirst));
      return;
    }
    if (state.refreshing || state.busy != null) return;
    emit(state.copyWith(refreshing: true));
    final product = state.checkout;
    if (product != null) {
      final landed = await _landed(product);
      if (isClosed) return;
      emit(
        state.copyWith(
          refreshing: false,
          effect: landed ? null : PlansEffect.notYet,
        ),
      );
      return;
    }
    await load();
    if (isClosed) return;
    emit(
      state.copyWith(
        refreshing: false,
        effect: state.entitlementsFailed ? null : PlansEffect.refreshed,
      ),
    );
  }

  /// Cancel on "Finish in your browser": stop waiting. A payment finished
  /// later still shows on the next load.
  void cancelCheckout() {
    if (state.checkout == null) return;
    emit(state.copyWith(checkout: () => null));
  }

  /// Manage: Stripe's Customer Portal in the browser (cancel, switch
  /// monthly and yearly, the card, invoices).
  Future<void> manage() async {
    final browser = _browser;
    if (browser == null) return;
    if (_accountId == null) {
      emit(state.copyWith(effect: PlansEffect.signInFirst));
      return;
    }
    if (state.portalOpening) return;
    emit(state.copyWith(portalOpening: true, failure: () => null));
    final r = await _repo.stripePortal();
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        _listenReturns(browser);
        final opened = await browser.openPage(value.url);
        if (isClosed) return;
        emit(
          opened
              ? state.copyWith(portalOpening: false)
              : state.copyWith(
                  portalOpening: false,
                  failure: () => const AppFailure(
                    FailureKind.unknown,
                    code: PlansCodes.browser,
                  ),
                  effect: PlansEffect.failed,
                ),
        );
      // Nothing bought through Stripe yet (or a self-hosted helper).
      case Err(failure: AppFailure(status: 404)):
        emit(
          state.copyWith(
            portalOpening: false,
            noPortal: true,
            effect: PlansEffect.nothingToManage,
          ),
        );
      case Err(:final failure):
        emit(
          state.copyWith(
            portalOpening: false,
            failure: () => failure,
            effect: PlansEffect.failed,
          ),
        );
    }
  }

  // ---- the phone's store ----------------------------------------------

  /// "Restore purchases": every purchase of the phone's store account goes
  /// to the cloud with `restore: true` (subscriptions and Lifetime Plus move
  /// to this account). On a computer, Refresh: Stripe purchases stay with
  /// the account that bought them.
  Future<void> restore() async {
    if (state.stripe) {
      await refresh();
      return;
    }
    if (_accountId == null) {
      emit(state.copyWith(effect: PlansEffect.signInFirst));
      return;
    }
    if (state.restoring || state.busy != null) return;
    _restoring = true;
    _restoreFailure = null;
    _restored.clear();
    emit(state.copyWith(restoring: true, restoredCount: 0));
    try {
      await _purchases.restore();
    } on Object catch (e) {
      Log.w('plans', 'restore failed', e);
      _restoreFailure = const AppFailure(FailureKind.unknown, code: 'store');
    }
    // The store hands what it found to [updates]: let it arrive, then wait
    // for the cloud to see each one.
    await Future<void>.delayed(Duration.zero);
    await _queue;
    _restoring = false;
    if (isClosed) return;
    final count = state.restoredCount;
    final failure = _restoreFailure;
    emit(
      state.copyWith(
        restoring: false,
        failure: () => count > 0 ? null : failure,
        effect: count > 0
            ? PlansEffect.restored
            : failure != null
            ? PlansEffect.failed
            : PlansEffect.nothingToRestore,
      ),
    );
  }

  /// "Move here": sends the purchase that belongs to another account again,
  /// moving it to this one.
  Future<void> moveHere() async {
    final p = state.toMove;
    if (p == null || state.busy != null) return;
    emit(state.copyWith(busy: () => p.productId));
    await _enqueue(() => _submit(p, restore: true));
  }

  /// The "belongs to another account" sheet was closed without moving it.
  void keepWhereItIs() => emit(state.copyWith(toMove: () => null));

  /// True once for each effect: several screens can listen at the same
  /// time (Plus with "Get more" over it), and one of them words it.
  bool claimEffect(int id) {
    if (wordedElsewhere || id <= _claimed) return false;
    _claimed = id;
    return true;
  }

  /// One purchase, however often the store sends it. Its signed text
  /// changes each time it's sent; the transaction's id doesn't.
  static String _key(StorePurchase p) =>
      '${p.productId} ${p.transactionId ?? p.verification}';

  /// [p] answers the purchase under way: the product asked for, or the one
  /// it switches from or to in its store group.
  bool _answers(StorePurchase p) {
    final busy = state.busy;
    if (busy == null) return false;
    final group = PlanProducts.group(busy);
    return p.productId == busy ||
        (group != null && PlanProducts.group(p.productId) == group);
  }

  /// The purchase under way after [p]: over when [p] answers it.
  String? _busyAfter(StorePurchase p) => _answers(p) ? null : state.busy;

  void _onUpdates(List<StorePurchase> purchases) {
    for (final p in purchases) {
      unawaited(_enqueue(() => _handle(p)));
    }
  }

  Future<void> _enqueue(Future<void> Function() job) =>
      _queue = _queue.then((_) => job()).catchError((Object e) {
        Log.w('plans', 'purchase handling failed', e);
      });

  Future<void> _handle(StorePurchase p) async {
    if (isClosed) return;
    switch (p.status) {
      case StorePurchaseStatus.pending:
        // Still asked for: thanked when it lands.
        final first = _said.add('pending ${_key(p)}');
        final news = first || _answers(p);
        emit(
          state.copyWith(
            busy: () => _busyAfter(p),
            effect: news ? PlansEffect.pending : null,
          ),
        );
      case StorePurchaseStatus.canceled:
        // Play doesn't say which product.
        _asked.remove(state.busy);
        emit(state.copyWith(busy: () => null));
      case StorePurchaseStatus.error:
        _asked.remove(state.busy);
        emit(
          state.copyWith(
            busy: () => null,
            failure: () =>
                AppFailure(FailureKind.unknown, code: p.errorCode ?? 'store'),
            effect: PlansEffect.failed,
          ),
        );
      case StorePurchaseStatus.purchased:
      case StorePurchaseStatus.restored:
        await _submit(
          p,
          restore: _restoring || p.status == StorePurchaseStatus.restored,
          quiet: _restoring,
        );
    }
  }

  /// Sends one store purchase to the cloud. [quiet]: part of a restore or a
  /// retry, so no effect of its own.
  Future<void> _submit(
    StorePurchase p, {
    required bool restore,
    bool quiet = false,
  }) async {
    if (_accountId == null) {
      // Signed out: the store keeps it unfinished and sends it again.
      if (!isClosed) emit(state.copyWith(busy: () => null));
      return;
    }
    final r = await _repo.submit(p, restore: restore);
    if (isClosed) return;
    final key = _key(p);
    switch (r) {
      case Ok(:final value):
        _unconfirmed.remove(key);
        await _purchases.finish(p);
        if (isClosed) return;
        final moved = state.toMove != null && restore && !_restoring;
        // Thanked when asked for here, once: a
        // renewal in the background and the store's repeats say nothing.
        final asked = _asked.remove(_answers(p) ? state.busy : p.productId);
        emit(
          state.copyWith(
            entitlements: () => value.entitlements,
            entitlementsFailed: false,
            busy: () => _busyAfter(p),
            toMove: () => null,
            failure: () => null,
            restoredCount: _restoring && _restored.add(key)
                ? state.restoredCount + 1
                : null,
            effect: _restoring
                ? null
                : moved
                ? PlansEffect.moved
                : asked
                ? PlansEffect.purchased
                : null,
          ),
        );
      case Err(:final failure):
        if (_restoring) _restoreFailure ??= failure;
        // The same refusal of the same purchase is said once.
        final first = _said.add('${failure.code} $key');
        final news = !quiet && (first || _answers(p));
        switch (failure.code) {
          // Another account's: keep it unfinished until it's moved.
          case 'other_account':
            emit(
              state.copyWith(
                busy: () => _busyAfter(p),
                toMove: () => p,
                failure: () => failure,
                effect: !news ? null : PlansEffect.otherAccount,
              ),
            );
          // Play's payment hasn't gone through: Play sends it again.
          case 'purchase_pending':
            emit(
              state.copyWith(
                busy: () => _busyAfter(p),
                effect: !news ? null : PlansEffect.pending,
              ),
            );
          default:
            // Refused for good (bad signature, another app): finish it so
            // it doesn't come back every launch. Anything else (offline,
            // the cloud or the store down) is tried again later.
            if (failure.status == 400) {
              _asked.remove(p.productId);
              _unconfirmed.remove(key);
              await _purchases.finish(p);
            } else {
              _unconfirmed[key] = p;
            }
            if (isClosed) return;
            emit(
              state.copyWith(
                busy: () => _busyAfter(p),
                failure: () => failure,
                effect: !news ? null : PlansEffect.failed,
              ),
            );
        }
    }
  }

  @override
  Future<void> close() async {
    await _updates?.cancel();
    await _accountChanges?.cancel();
    await _returns?.cancel();
    await super.close();
  }
}
