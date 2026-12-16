import 'package:camstead/core/api/api_errors.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:camstead/features/plans/domain/plans_repository.dart';
import 'package:camstead/features/plans/domain/purchases.dart';
import 'package:dio/dio.dart';

/// [PlansRepository] over the account's Dio (bearer token, refresh on
/// expiry: the account module's `AccountAuthInterceptor`).
class CloudPlansRepository implements PlansRepository {
  CloudPlansRepository({required Dio dio}) : _dio = dio;

  final Dio _dio;

  /// The offer needs no account: sent without a token.
  static final _anonymous = Options(extra: {'auth': false});

  @override
  Future<Result<Entitlements>> entitlements() =>
      _get('/v1/me/entitlements', Entitlements.fromJson);

  @override
  Future<Result<PlanOffer>> offer() =>
      _get('/v1/plans/offer', PlanOffer.fromJson, options: _anonymous);

  @override
  Future<Result<StripePrices>> stripePrices() => _get(
    '/v1/plans/stripe/prices',
    StripePrices.fromJson,
    options: _anonymous,
  );

  @override
  Future<Result<PurchaseResult>> submit(
    StorePurchase purchase, {
    required bool restore,
  }) async {
    final (path, body) = switch (purchase.toRequest(restore: restore)) {
      final ApplePurchaseRequest r => ('/v1/purchases/apple', r.toJson()),
      final GooglePurchaseRequest r => ('/v1/purchases/google', r.toJson()),
      _ => throw ArgumentError.value(purchase, 'purchase'),
    };
    try {
      final res = await _dio.post<Map<String, dynamic>>(path, data: body);
      return Ok(PurchaseResult.fromJson(res.data!));
    } on DioException catch (e) {
      return Err(failureFromDio(e));
    }
  }

  @override
  Future<Result<StripeUrl>> stripeCheckout(String productId) => _post(
    '/v1/purchases/stripe/checkout',
    StripeCheckoutRequest(productId).toJson(),
    StripeUrl.fromJson,
  );

  @override
  Future<Result<StripeUrl>> stripePortal() =>
      _post('/v1/purchases/stripe/portal', null, StripeUrl.fromJson);

  Future<Result<T>> _post<T>(
    String path,
    Map<String, dynamic>? body,
    T Function(Map<String, dynamic>) parse,
  ) async {
    try {
      final res = await _dio.post<Map<String, dynamic>>(path, data: body);
      return Ok(parse(res.data!));
    } on DioException catch (e) {
      return Err(failureFromDio(e));
    }
  }

  Future<Result<T>> _get<T>(
    String path,
    T Function(Map<String, dynamic>) parse, {
    Options? options,
  }) async {
    try {
      final res = await _dio.get<Map<String, dynamic>>(path, options: options);
      return Ok(parse(res.data!));
    } on DioException catch (e) {
      return Err(failureFromDio(e));
    }
  }
}
