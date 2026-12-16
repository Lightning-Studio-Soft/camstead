import 'dart:async';

import 'package:camstead/core/api/api_errors.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/legal/terms.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/features/account/data/account_tokens.dart';
import 'package:camstead/features/account/data/browser_sign_in.dart';
import 'package:camstead/features/account/data/social_sign_in.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:dio/dio.dart';

/// [AccountRepository] over Camstead cloud's auth API. With `browser` (a
/// computer, ADR 0111), Apple and Google sign in on the cloud's page in
/// the browser and the app swaps the code it hands back for a session;
/// otherwise through the providers' sheets.
class CloudAccountRepository implements AccountRepository {
  CloudAccountRepository({
    required Dio dio,
    required AccountTokens tokens,
    required AppleSignIn apple,
    required GoogleSignInFlow google,
    BrowserSignIn? browser,
  }) : _dio = dio,
       _tokens = tokens,
       _apple = apple,
       _google = google,
       _browser = browser;

  final Dio _dio;
  final AccountTokens _tokens;
  final AppleSignIn _apple;
  final GoogleSignInFlow _google;
  final BrowserSignIn? _browser;

  /// What the cloud's browser page offers, asked once (again after a
  /// failure).
  Future<Set<String>>? _offered;

  /// Sign-in calls carry no bearer token: with one, the cloud would link the
  /// identity to the signed-in account instead.
  static final _anonymous = Options(extra: {'auth': false});

  @override
  Future<Account?> load() async => (await _tokens.current())?.account;

  @override
  Stream<void> get revoked => _tokens.revoked;

  @override
  Future<bool> appleAvailable() async => _browser == null
      ? await _apple.isAvailable()
      : (await _browserProviders()).contains('apple');

  @override
  Future<bool> googleAvailable() async => _browser == null
      ? _google.configured
      : (await _browserProviders()).contains('google');

  @override
  bool get browserSignIn => _browser != null;

  @override
  void cancelSignIn() => _browser?.cancel();

  Future<Set<String>> _browserProviders() => _offered ??= _askProviders();

  Future<Set<String>> _askProviders() async {
    try {
      final res = await _dio.get<Map<String, dynamic>>(
        '/v1/auth/browser/providers',
        options: Options(
          extra: {'auth': false},
          receiveTimeout: const Duration(seconds: 8),
        ),
      );
      return {
        for (final p in (res.data?['providers'] as List? ?? const []))
          if (p is String) p,
      };
    } on DioException catch (e) {
      Log.w('account', 'browser sign-in providers not loaded', e);
      _offered = null;
      return const {};
    }
  }

  /// Apple or Google on the cloud's page: the code it hands back, swapped
  /// with this sign-in's verifier.
  Future<SignInOutcome> _inBrowser(
    BrowserSignIn browser,
    BrowserProvider provider,
  ) async {
    final out = await browser.signIn<SignInOutcome>(
      provider: provider,
      finish: (h) => _signIn('/v1/auth/browser/exchange', h.toJson()),
      succeeded: (o) => o is SignedIn,
    );
    return switch (out) {
      BrowserHandedOff(:final result) => result,
      BrowserSignInCancelled() => const SignInCancelled(),
      BrowserSignInFailed(:final reason) => SignInFailed(
        AppFailure(FailureKind.unknown, code: 'browser', message: reason),
      ),
    };
  }

  @override
  Future<Result<int>> startEmail(String email) async {
    try {
      final res = await _dio.post<Map<String, dynamic>>(
        '/v1/auth/email/start',
        data: {'email': email.trim()},
        options: _anonymous,
      );
      return Ok((res.data?['resendAfterSeconds'] as num?)?.toInt() ?? 30);
    } on DioException catch (e) {
      return Err(failureFromDio(e));
    }
  }

  @override
  Future<SignInOutcome> verifyEmail(String email, String code) => _signIn(
    '/v1/auth/email/verify',
    {'email': email.trim(), 'code': code.trim()},
  );

  @override
  Future<SignInOutcome> signInWithApple() async {
    if (_browser case final browser?) {
      return await _inBrowser(browser, BrowserProvider.apple);
    }
    final AppleCredential? credential;
    try {
      credential = await _apple.signIn();
    } on Object catch (e) {
      Log.w('account', 'apple sign-in failed', e);
      return _providerFailed(e);
    }
    if (credential == null) return const SignInCancelled();
    return await _signIn('/v1/auth/apple', credential.toJson());
  }

  @override
  Future<SignInOutcome> signInWithGoogle() async {
    if (_browser case final browser?) {
      return await _inBrowser(browser, BrowserProvider.google);
    }
    final String? idToken;
    try {
      idToken = await _google.signIn();
    } on Object catch (e) {
      Log.w('account', 'google sign-in failed', e);
      return _providerFailed(e);
    }
    if (idToken == null) return const SignInCancelled();
    final out = await _signIn('/v1/auth/google', {'idToken': idToken});
    if (out is! SignedIn) await _google.signOut();
    return out;
  }

  SignInOutcome _providerFailed(Object e) => SignInFailed(
    AppFailure(FailureKind.unknown, code: 'provider', message: '$e'),
  );

  Future<SignInOutcome> _signIn(String path, Map<String, dynamic> body) async {
    try {
      final res = await _dio.post<Map<String, dynamic>>(
        path,
        data: body,
        options: _anonymous,
      );
      final session = AccountSession.fromJson(res.data!);
      await _tokens.save(session);
      return SignedIn(session.account, isNew: session.isNewUser);
    } on DioException catch (e) {
      return SignInFailed(failureFromDio(e));
    }
  }

  @override
  Future<Result<Account>> refreshAccount() async {
    try {
      final res = await _dio.get<Map<String, dynamic>>('/v1/me');
      final account = Account.fromJson(res.data!);
      final s = await _tokens.current();
      if (s != null) await _tokens.save(s.withAccount(account));
      return Ok(account);
    } on DioException catch (e) {
      return Err(failureFromDio(e));
    }
  }

  @override
  Future<Result<TermsRecord>> acceptTerms(String version) async {
    try {
      final res = await _dio.post<Map<String, dynamic>>(
        '/v1/me/terms',
        data: {'version': version},
      );
      final terms = TermsRecord.fromJson(res.data!);
      final s = await _tokens.current();
      if (s != null) {
        await _tokens.save(s.withAccount(s.account.withTerms(terms)));
      }
      return Ok(terms);
    } on DioException catch (e) {
      return Err(failureFromDio(e));
    }
  }

  @override
  Future<Result<List<AccountDevice>>> devices() async {
    try {
      final res = await _dio.get<Map<String, dynamic>>('/v1/auth/sessions');
      final list = (res.data?['sessions'] as List? ?? const [])
          .map((e) => AccountDevice.fromJson((e as Map).cast()))
          .toList();
      return Ok(list);
    } on DioException catch (e) {
      return Err(failureFromDio(e));
    }
  }

  @override
  Future<Result<void>> signOutDevice(String id) async {
    try {
      await _dio.delete<void>('/v1/auth/sessions/${Uri.encodeComponent(id)}');
      return const Ok(null);
    } on DioException catch (e) {
      return Err(failureFromDio(e));
    }
  }

  @override
  Future<void> signOut() async {
    if (await _tokens.current() != null) {
      try {
        await _dio.post<void>(
          '/v1/auth/logout',
          options: Options(receiveTimeout: const Duration(seconds: 5)),
        );
      } on DioException catch (e) {
        Log.w('account', 'logout not confirmed; the session will expire', e);
      }
    }
    await _google.signOut();
    await _tokens.clear();
  }

  @override
  Future<Result<void>> deleteAccount() async {
    try {
      await _dio.delete<void>('/v1/me');
    } on DioException catch (e) {
      return Err(failureFromDio(e));
    }
    await _google.signOut();
    await _tokens.clear();
    return const Ok(null);
  }
}
