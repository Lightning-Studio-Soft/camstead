import 'dart:async';
import 'dart:convert';

import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:in_app_purchase_platform_interface/in_app_purchase_platform_interface.dart';

/// An iPhone's screens on this Linux machine. [os] decides what the screens
/// offer, so every journey sees the phone app. What needs an iPhone's own
/// plugin is off, and only the store is replaced ([FakeStore], at the
/// plugin's edge). What's off here is in docs/qa/USER_FLOWS.md, "By hand".
class PhoneCaps extends PlatformCaps {
  const PhoneCaps({this.hubInside = false}) : super(AppOs.ios);

  /// Phone only: the hub library in the app (one at a time: fixed ports).
  final bool hubInside;

  @override
  bool get phoneHub => hubInside;
  @override
  bool get storePurchases => true;
  @override
  bool get stripeCheckout => false;
  @override
  bool get gallery => false;
  @override
  bool get networkWatch => false;
  @override
  bool get geofences => false;
  @override
  bool get fcmPush => false;
  @override
  bool get bluetoothSetup => false;
  @override
  bool get wifiName => false;
  @override
  bool get appleMatter => false;
  @override
  bool get appleSignIn => false;
  @override
  bool get googleSignInSheet => false;
  @override
  bool get appSettings => false;
  @override
  bool get qrScanner => false;
  @override
  bool get biometrics => false;
}

/// What the store does with the next purchase.
enum StoreAnswer {
  ok,

  /// StoreKit hands one transaction over twice: as the purchase's answer and
  /// again through `Transaction.updates`.
  okTwice,

  /// Ask to Buy, or a bank's approval: [FakeStore.approve] finishes it.
  pending,
  cancelled,
  failed,
}

/// The App Store at the plugin's edge (`InAppPurchasePlatform`): the app's
/// own StorePlanPurchases, PlansCubit and cloud calls all run. Its
/// transactions are Xcode's StoreKit testing ones, which the local cloud
/// takes (contracts/purchases.md), so the cloud checks and records them.
class FakeStore extends InAppPurchasePlatform {
  FakeStore() {
    InAppPurchasePlatform.instance = this;
  }

  final _updates = StreamController<List<PurchaseDetails>>.broadcast();

  /// What the next purchases do (ok when empty).
  final List<StoreAnswer> answers = [];

  /// What the app asked for: product ids, in order.
  final List<String> asked = [];

  /// Transactions the app finished.
  final List<String> finished = [];
  final List<PurchaseDetails> _owned = [];
  PurchaseDetails? _waiting;
  static int _next = DateTime.now().microsecondsSinceEpoch;

  /// Everything bought here so far, newest last.
  List<PurchaseDetails> get owned => List.unmodifiable(_owned);

  /// The free month is there for a first subscription.
  static void offerFreeMonth(WidgetTester tester, {required bool eligible}) {
    const codec = StandardMessageCodec();
    tester.binding.defaultBinaryMessenger.setMockMessageHandler(
      'dev.flutter.pigeon.in_app_purchase_storekit.InAppPurchase2API'
      '.isIntroductoryOfferEligible',
      (_) async => codec.encodeMessage(<Object?>[eligible]),
    );
  }

  /// Bought once, never renewed.
  static const Set<String> _once = {
    PlanProducts.lifetime,
    PlanProducts.lifetimeFounder,
    PlanProducts.topup10,
  };

  static int? _cents(String id) {
    if (StripeCatalogue.usCents[id] case final c?) return c;
    if (id.startsWith('recording.tier.')) {
      return int.tryParse(id.substring('recording.tier.'.length));
    }
    return null;
  }

  @override
  Stream<List<PurchaseDetails>> get purchaseStream => _updates.stream;

  @override
  Future<bool> isAvailable() async => true;

  @override
  Future<String> countryCode() async => 'USA';

  @override
  Future<ProductDetailsResponse> queryProductDetails(Set<String> ids) async {
    final found = <ProductDetails>[];
    final missing = <String>[];
    for (final id in ids) {
      final cents = _cents(id);
      if (cents == null) {
        missing.add(id);
        continue;
      }
      found.add(
        ProductDetails(
          id: id,
          title: id,
          description: id,
          price: '\$${(cents / 100).toStringAsFixed(2)}',
          rawPrice: cents / 100,
          currencyCode: 'USD',
        ),
      );
    }
    return ProductDetailsResponse(productDetails: found, notFoundIDs: missing);
  }

  /// A transaction as Xcode's StoreKit testing signs it: a JWS the local
  /// cloud takes unsigned (contracts/purchases.md, Local development), and
  /// the same shape the app sends from a real phone.
  PurchaseDetails transaction(
    String productId, {
    required String? accountToken,
    PurchaseStatus status = PurchaseStatus.purchased,
    bool trial = false,
  }) {
    final id = '${_next++}';
    final now = DateTime.now();
    final days = productId.endsWith('yearly') || productId.endsWith('annual')
        ? 365
        : 30;
    final once = _once.contains(productId);
    String part(Map<String, Object?> j) =>
        base64Url.encode(utf8.encode(jsonEncode(j))).replaceAll('=', '');
    final signed = [
      part({'alg': 'ES256', 'typ': 'JWT'}),
      part({
        'transactionId': id,
        'originalTransactionId': id,
        'bundleId': 'com.mycamstead.app',
        'productId': productId,
        'purchaseDate': now.millisecondsSinceEpoch,
        'originalPurchaseDate': now.millisecondsSinceEpoch,
        if (!once)
          'expiresDate': now.add(Duration(days: days)).millisecondsSinceEpoch,
        'quantity': 1,
        'type': once
            ? (productId.contains('topup') ? 'Consumable' : 'Non-Consumable')
            : 'Auto-Renewable Subscription',
        'appAccountToken': ?accountToken,
        'inAppOwnershipType': 'PURCHASED',
        'signedDate': now.millisecondsSinceEpoch,
        'environment': 'Xcode',
        if (trial) ...{'offerType': 1, 'offerDiscountType': 'FREE_TRIAL'},
      }),
      'xcode',
    ].join('.');
    return _details(productId, id, signed, status);
  }

  static PurchaseDetails _details(
    String productId,
    String? id,
    String signed,
    PurchaseStatus status,
  ) => PurchaseDetails(
    purchaseID: id,
    productID: productId,
    verificationData: PurchaseVerificationData(
      localVerificationData: signed,
      serverVerificationData: signed,
      source: 'app_store',
    ),
    transactionDate: '${DateTime.now().millisecondsSinceEpoch}',
    status: status,
  )..pendingCompletePurchase = status == PurchaseStatus.purchased;

  Future<bool> _buy(PurchaseParam p) async {
    final id = p.productDetails.id;
    asked.add(id);
    final answer = answers.isEmpty ? StoreAnswer.ok : answers.removeAt(0);
    final t = transaction(id, accountToken: p.applicationUserName);
    // The sheet takes a moment, as a person does.
    unawaited(
      Future<void>.delayed(const Duration(milliseconds: 300), () async {
        switch (answer) {
          case StoreAnswer.ok:
            _owned.add(t);
            _updates.add([t]);
          case StoreAnswer.okTwice:
            _owned.add(t);
            _updates
              ..add([t])
              ..add([
                _details(
                  id,
                  t.purchaseID,
                  t.verificationData.serverVerificationData,
                  PurchaseStatus.purchased,
                ),
              ]);
          case StoreAnswer.pending:
            _waiting = t;
            _updates.add([_details(id, null, '', PurchaseStatus.pending)]);
          case StoreAnswer.cancelled:
            _updates.add([_details(id, null, '', PurchaseStatus.canceled)]);
          case StoreAnswer.failed:
            _updates.add([
              _details(id, null, '', PurchaseStatus.error)
                ..error = IAPError(
                  source: 'app_store',
                  code: 'storekit_unknown',
                  message: 'journey',
                ),
            ]);
        }
      }),
    );
    return true;
  }

  /// The parent approved it: StoreKit sends the transaction at last.
  void approve() {
    final t = _waiting!;
    _waiting = null;
    _owned.add(t);
    _updates.add([t]);
  }

  /// A transaction this Apple account holds for another Camstead account.
  void ownElsewhere(PurchaseDetails t) => _owned.add(t);

  @override
  Future<bool> buyNonConsumable({required PurchaseParam purchaseParam}) =>
      _buy(purchaseParam);

  @override
  Future<bool> buyConsumable({
    required PurchaseParam purchaseParam,
    bool autoConsume = true,
  }) => _buy(purchaseParam);

  @override
  Future<void> completePurchase(PurchaseDetails purchase) async {
    finished.add(purchase.purchaseID ?? '');
  }

  @override
  Future<void> restorePurchases({String? applicationUserName}) async {
    for (final t in _owned) {
      _updates.add([
        _details(
          t.productID,
          t.purchaseID,
          t.verificationData.serverVerificationData,
          PurchaseStatus.restored,
        ),
      ]);
    }
  }
}

/// The phone's "Allow notifications": off until asked, then [answer].
class PhonePermission implements AlertPermission {
  AlertAccess access = AlertAccess.off;
  AlertAccess answer = AlertAccess.on;
  int settingsOpened = 0;

  /// Times iOS was asked, or its Settings opened.
  int asked = 0;

  @override
  Future<AlertAccess> status() async => access;

  @override
  Future<AlertAccess> request() async {
    asked++;
    return access = answer;
  }

  @override
  Future<void> openSettings() async {
    asked++;
    settingsOpened++;
  }
}
