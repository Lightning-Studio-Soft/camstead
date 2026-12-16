import 'dart:async';
import 'dart:convert';

import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:clock/clock.dart';
import 'package:dio/dio.dart';

/// Holds this phone's account session (Keychain or Keystore, through
/// [SecretStore]) and refreshes it single-flight: concurrent callers share
/// one `/v1/auth/refresh`. A rejected refresh token clears the session and
/// emits on [revoked]; hubs and settings on the phone are never touched.
class AccountTokens {
  AccountTokens({
    required SecretStore secrets,
    required Dio refreshDio,
    required Clock clock,
  }) : _secrets = secrets,
       _refreshDio = refreshDio,
       _clock = clock;

  static const key = 'account.session';

  final SecretStore _secrets;
  final Dio _refreshDio;
  final Clock _clock;
  AccountSession? _session;
  bool _loaded = false;
  Future<AccountSession?>? _refreshing;
  final _revoked = StreamController<void>.broadcast();

  /// Emits when the cloud rejected the refresh token (signed out elsewhere,
  /// or the account was deleted).
  Stream<void> get revoked => _revoked.stream;

  Future<AccountSession?> current() async {
    if (!_loaded) {
      final raw = await _secrets.read(key);
      if (raw != null) {
        try {
          _session = AccountSession.fromJson(
            (jsonDecode(raw) as Map).cast<String, dynamic>(),
          );
        } on Object catch (e) {
          // Only the type: the message can quote the stored tokens.
          Log.w('account', 'stored session unreadable (${e.runtimeType})');
          await _secrets.delete(key);
        }
      }
      _loaded = true;
    }
    return _session;
  }

  Future<void> save(AccountSession s) async {
    _session = s;
    _loaded = true;
    await _secrets.write(key, jsonEncode(s.toJson()));
  }

  Future<void> clear() async {
    _session = null;
    _loaded = true;
    await _secrets.delete(key);
  }

  /// A fresh access token (refreshing when it expires within 30 s), or null
  /// with no session or a failed refresh.
  Future<String?> accessToken() async {
    final s = await current();
    if (s == null) return null;
    final soon = _clock.now().toUtc().add(const Duration(seconds: 30));
    if (s.accessTokenExpiresAt.isAfter(soon)) return s.accessToken;
    return (await refresh())?.accessToken;
  }

  /// Forces a refresh (after a 401 `token_expired`). Single-flight.
  Future<AccountSession?> refresh() =>
      _refreshing ??= _refresh().whenComplete(() => _refreshing = null);

  Future<AccountSession?> _refresh() async {
    final s = await current();
    if (s == null) return null;
    try {
      final res = await _refreshDio.post<Map<String, dynamic>>(
        '/v1/auth/refresh',
        data: {'refreshToken': s.refreshToken},
      );
      final next = AccountSession.fromJson(res.data!);
      await save(next);
      return next;
    } on DioException catch (e) {
      final status = e.response?.statusCode;
      if (status == 401 || status == 400) {
        Log.w('account', 'refresh rejected ($status); signed out');
        await clear();
        _revoked.add(null);
      }
      return null;
    }
  }

  Future<void> dispose() => _revoked.close();
}

/// Adds the bearer token, and retries once after a refresh when the cloud
/// answers 401 `token_expired`. Sign-in calls set
/// `Options(extra: {'auth': false})`.
class AccountAuthInterceptor extends QueuedInterceptor {
  AccountAuthInterceptor(this._tokens, this._dio);

  final AccountTokens _tokens;
  final Dio _dio;

  @override
  Future<void> onRequest(
    RequestOptions options,
    RequestInterceptorHandler handler,
  ) async {
    if (options.extra['auth'] != false) {
      final token = await _tokens.accessToken();
      if (token != null) options.headers['Authorization'] = 'Bearer $token';
    }
    handler.next(options);
  }

  @override
  Future<void> onError(
    DioException err,
    ErrorInterceptorHandler handler,
  ) async {
    final data = err.response?.data;
    final code = data is Map && data['error'] is Map
        ? (data['error'] as Map)['code']
        : null;
    final retried = err.requestOptions.extra['retried'] == true;
    if (err.response?.statusCode == 401 &&
        code == 'token_expired' &&
        !retried) {
      final fresh = await _tokens.refresh();
      if (fresh != null) {
        final opts = err.requestOptions
          ..headers['Authorization'] = 'Bearer ${fresh.accessToken}'
          ..extra['retried'] = true;
        try {
          return handler.resolve(await _dio.fetch<dynamic>(opts));
        } on DioException catch (e) {
          return handler.next(e);
        }
      }
    }
    handler.next(err);
  }
}
