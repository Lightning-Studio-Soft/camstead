import 'dart:ui' show PlatformDispatcher;

import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/account/data/account_tokens.dart';
import 'package:clock/clock.dart';
import 'package:dio/dio.dart';

/// Camstead cloud's API for the signed-in account: one dio with the
/// account's bearer token (refreshed single-flight, [AccountTokens]) that
/// the account and homes repositories share. Calls with
/// `Options(extra: {'auth': false})` go without a token.
class CloudApi {
  CloudApi({required this.dio, required this.tokens});

  /// Against [cloudUrl], naming this phone like the account's sign-ins do.
  factory CloudApi.create({
    required String cloudUrl,
    required DeviceIdentity identity,
    required SecretStore secrets,
    required Clock clock,
  }) {
    Dio cloud() => Dio(
      BaseOptions(
        baseUrl: cloudUrl,
        connectTimeout: const Duration(seconds: 10),
        receiveTimeout: const Duration(seconds: 20),
      ),
    )..interceptors.add(_DeviceHeaders(identity));
    final dio = cloud();
    final tokens = AccountTokens(
      secrets: secrets,
      refreshDio: cloud(),
      clock: clock,
    );
    dio.interceptors.add(AccountAuthInterceptor(tokens, dio));
    return CloudApi(dio: dio, tokens: tokens);
  }

  final Dio dio;
  final AccountTokens tokens;

  /// No bearer token on this call.
  static final anonymous = Options(extra: {'auth': false});
}

/// Names the phone for the account's device list and asks for the sign-in
/// email in the phone's language.
class _DeviceHeaders extends Interceptor {
  _DeviceHeaders(this._identity);

  final DeviceIdentity _identity;
  String? _name;

  @override
  Future<void> onRequest(
    RequestOptions options,
    RequestInterceptorHandler handler,
  ) async {
    _name ??= await _identity.name();
    options.headers
      ..['x-camstead-platform'] = _identity.platform
      ..['x-camstead-device-name'] = _name
      ..['accept-language'] = PlatformDispatcher.instance.locale
          .toLanguageTag();
    handler.next(options);
  }
}
