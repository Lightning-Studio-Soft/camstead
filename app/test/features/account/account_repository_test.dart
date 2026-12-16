import 'dart:convert';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/account/data/account_tokens.dart';
import 'package:camstead/features/account/data/cloud_account_repository.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:clock/clock.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';

import 'account_fakes.dart';

final _now = DateTime.utc(2026, 10, 11, 12, 5);

class _Harness {
  _Harness(CloudHandler handler) {
    cloud = FakeCloud(handler);
    refreshCloud = FakeCloud(handler);
    final dio = Dio(BaseOptions(baseUrl: 'https://api.example'))
      ..httpClientAdapter = cloud;
    final refreshDio = Dio(BaseOptions(baseUrl: 'https://api.example'))
      ..httpClientAdapter = refreshCloud;
    tokens = AccountTokens(
      secrets: secrets,
      refreshDio: refreshDio,
      clock: Clock.fixed(_now),
    );
    dio.interceptors.add(AccountAuthInterceptor(tokens, dio));
    repo = CloudAccountRepository(
      dio: dio,
      tokens: tokens,
      apple: apple,
      google: google,
    );
  }

  final secrets = MemorySecretStore();
  final apple = FakeApple();
  final google = FakeGoogle();
  late final FakeCloud cloud;
  late final FakeCloud refreshCloud;
  late final AccountTokens tokens;
  late final CloudAccountRepository repo;
}

Map<String, dynamic> _session({
  String access = 'access-1',
  String refresh = 'refresh-1',
  DateTime? expires,
}) => {
  ...authFixture('session.json'),
  'accessToken': access,
  'refreshToken': refresh,
  'accessTokenExpiresAt': (expires ?? _now.add(const Duration(minutes: 15)))
      .toIso8601String(),
};

void main() {
  test('the fixtures parse as the cloud sends them', () {
    final s = AccountSession.fromJson(authFixture('session.json'));
    expect(s.isNewUser, isTrue);
    expect(s.account.providers, [SignInProvider.apple]);
    expect(s.accessTokenExpiresAt, DateTime.utc(2026, 10, 11, 12, 15));
    final u = Account.fromJson(authFixture('user.json'));
    expect(u.providers, [SignInProvider.email, SignInProvider.google]);
    expect(u.displayName, isNull);
    final list = (authFixture('sessions.json')['sessions'] as List)
        .map((e) => AccountDevice.fromJson((e as Map).cast()))
        .toList();
    expect(list.first.current, isTrue);
    expect(list.last.deviceName, isNull);
    expect(list.last.platform, isNull);
  });

  test('requests match the request fixtures', () {
    const apple = AppleCredential(
      identityToken: 'eyJraWQiOiJhcHBsZSJ9.e30.c2ln',
      rawNonce: 'bm9uY2Utbm9uY2Utbm9uY2Utbm9uY2Utbm9uY2Utbm9u',
      authorizationCode: 'c0de',
      displayName: 'Sam',
    );
    expect(apple.toJson(), authFixture('apple_request.json'));
    const bare = AppleCredential(identityToken: 't', rawNonce: 'n');
    expect(bare.toJson(), {'identityToken': 't', 'rawNonce': 'n'});
  });

  test('email: a code, then a session kept in secure storage', () async {
    final h = _Harness(
      (r) => switch (r.path) {
        '/v1/auth/email/start' => (202, authFixture('email_start.json')),
        '/v1/auth/email/verify' => (200, _session()),
        _ => (404, null),
      },
    );
    expect((await h.repo.startEmail(' sam@example.com ')).valueOrNull, 30);
    final out = await h.repo.verifyEmail('sam@example.com', '123456');
    expect(out, isA<SignedIn>());
    expect((out as SignedIn).isNew, isTrue);
    final start = h.cloud.requests.first;
    expect(start.data, authFixture('email_start_request.json'));
    expect(h.cloud.requests[1].data, authFixture('email_verify_request.json'));
    // Sign-in calls never carry a bearer (the cloud would link instead).
    expect(
      h.cloud.requests.every((r) => !r.headers.containsKey('Authorization')),
      isTrue,
    );
    final stored =
        jsonDecode((await h.secrets.read(AccountTokens.key))!) as Map;
    expect(stored['refreshToken'], 'refresh-1');
    expect(
      await h.repo.load(),
      Account(
        id: sam.id,
        email: sam.email,
        providers: sam.providers,
        displayName: sam.displayName,
        createdAt: DateTime.utc(2026, 10, 11, 12),
      ),
    );
  });

  test('a wrong code keeps the cloud code for the screen', () async {
    final h = _Harness((r) => (400, authFixture('error_invalid_code.json')));
    final out = await h.repo.verifyEmail('sam@example.com', '000000');
    expect(out, isA<SignInFailed>());
    expect((out as SignInFailed).failure.code, 'invalid_code');
    expect(await h.repo.load(), isNull);
  });

  test('apple sends the credential; cancel sends nothing', () async {
    final h = _Harness((r) => (200, _session()));
    expect(await h.repo.signInWithApple(), isA<SignedIn>());
    expect(h.cloud.requests.single.path, '/v1/auth/apple');
    expect(h.cloud.requests.single.data, {
      'identityToken': 'apple-id-token',
      'rawNonce': 'raw-nonce',
      'authorizationCode': 'c0de',
      'displayName': 'Sam',
    });
    h.apple.credential = null;
    expect(await h.repo.signInWithApple(), isA<SignInCancelled>());
    expect(h.cloud.requests, hasLength(1));
  });

  test('a provider sheet error is a failure, not a crash', () async {
    final h = _Harness((r) => (200, _session()));
    h.apple.error = Exception('sheet broke');
    final out = await h.repo.signInWithApple();
    expect((out as SignInFailed).failure.code, 'provider');
    expect(h.cloud.requests, isEmpty);
  });

  test('google: the ID token; a refused one signs out of Google', () async {
    final h = _Harness((r) => (200, _session()));
    expect(await h.repo.signInWithGoogle(), isA<SignedIn>());
    expect(h.cloud.requests.single.data, {'idToken': 'google-id-token'});
    h.cloud.handler = (r) => (
      400,
      {
        'error': {'code': 'invalid_token', 'message': 'Invalid token'},
      },
    );
    final out = await h.repo.signInWithGoogle();
    expect((out as SignInFailed).failure.code, 'invalid_token');
    expect(h.google.signOuts, 1);
  });

  test(
    'an expired access token is refreshed once for parallel calls',
    () async {
      final h = _Harness(
        (r) => switch (r.path) {
          '/v1/me' =>
            r.headers['Authorization'] == 'Bearer access-2'
                ? (200, authFixture('user.json'))
                : (
                    401,
                    {
                      'error': {
                        'code': 'token_expired',
                        'message': 'Session expired',
                      },
                    },
                  ),
          '/v1/auth/sessions' => (200, authFixture('sessions.json')),
          '/v1/auth/refresh' => (
            200,
            _session(access: 'access-2', refresh: 'refresh-2'),
          ),
          _ => (404, null),
        },
      );
      await h.tokens.save(
        AccountSession.fromJson(
          _session(expires: _now.subtract(const Duration(minutes: 1))),
        ),
      );
      final results = await (h.repo.refreshAccount(), h.repo.devices()).wait;
      expect(results.$1.valueOrNull?.providers, [
        SignInProvider.email,
        SignInProvider.google,
      ]);
      expect(results.$2.valueOrNull, hasLength(2));
      expect(
        h.refreshCloud.requests.where((r) => r.path == '/v1/auth/refresh'),
        hasLength(1),
      );
      expect(h.refreshCloud.requests.single.data, {
        'refreshToken': 'refresh-1',
      });
      // The fresh profile is kept for offline starts.
      expect((await h.repo.load())?.providers, [
        SignInProvider.email,
        SignInProvider.google,
      ]);
    },
  );

  test('a token_expired answer refreshes and retries once', () async {
    var calls = 0;
    final h = _Harness((r) {
      if (r.path == '/v1/auth/refresh') {
        return (200, _session(access: 'access-2'));
      }
      calls++;
      return r.headers['Authorization'] == 'Bearer access-2'
          ? (200, authFixture('user.json'))
          : (
              401,
              {
                'error': {
                  'code': 'token_expired',
                  'message': 'Session expired',
                },
              },
            );
    });
    await h.tokens.save(AccountSession.fromJson(_session()));
    expect((await h.repo.refreshAccount()).isOk, isTrue);
    expect(calls, 2);
  });

  test('a rejected refresh token signs out and says so', () async {
    final h = _Harness(
      (r) => r.path == '/v1/auth/refresh'
          ? (
              401,
              {
                'error': {'code': 'session_revoked', 'message': 'Signed out'},
              },
            )
          : (
              401,
              {
                'error': {
                  'code': 'token_expired',
                  'message': 'Session expired',
                },
              },
            ),
    );
    await h.tokens.save(AccountSession.fromJson(_session(expires: _now)));
    final revoked = expectLater(h.repo.revoked, emits(null));
    final r = await h.repo.refreshAccount();
    expect(r.isOk, isFalse);
    await revoked;
    expect(await h.repo.load(), isNull);
    expect(await h.secrets.read(AccountTokens.key), isNull);
  });

  test('offline refresh keeps the session', () async {
    final h = _Harness(
      (r) => throw DioException.connectionError(
        requestOptions: r,
        reason: 'offline',
      ),
    );
    await h.tokens.save(AccountSession.fromJson(_session(expires: _now)));
    final r = await h.repo.refreshAccount();
    expect(r.failureOrNull?.kind, FailureKind.offline);
    expect(await h.repo.load(), isNotNull);
  });

  test('sign out clears the phone even offline', () async {
    final h = _Harness(
      (r) => throw DioException.connectionError(
        requestOptions: r,
        reason: 'offline',
      ),
    );
    await h.tokens.save(AccountSession.fromJson(_session()));
    await h.repo.signOut();
    expect(h.cloud.requests.single.path, '/v1/auth/logout');
    expect(h.cloud.requests.single.headers['Authorization'], 'Bearer access-1');
    expect(await h.repo.load(), isNull);
    expect(h.google.signOuts, 1);
  });

  test('delete: online only, then signed out', () async {
    final h = _Harness(
      (r) => throw DioException.connectionError(
        requestOptions: r,
        reason: 'offline',
      ),
    );
    await h.tokens.save(AccountSession.fromJson(_session()));
    final offline = await h.repo.deleteAccount();
    expect(offline.failureOrNull?.kind, FailureKind.offline);
    expect(await h.repo.load(), isNotNull, reason: 'still signed in');
    h.cloud.handler = (r) => (202, null);
    expect((await h.repo.deleteAccount()).isOk, isTrue);
    expect(h.cloud.requests.last.method, 'DELETE');
    expect(h.cloud.requests.last.path, '/v1/me');
    expect(await h.repo.load(), isNull);
  });

  test('signing out another phone', () async {
    final h = _Harness((r) => (204, null));
    await h.tokens.save(AccountSession.fromJson(_session()));
    expect((await h.repo.signOutDevice('s/2')).isOk, isTrue);
    expect(h.cloud.requests.single.method, 'DELETE');
    expect(h.cloud.requests.single.uri.path, '/v1/auth/sessions/s%2F2');
  });

  test('an unreadable stored session counts as signed out', () async {
    final h = _Harness((r) => (404, null));
    await h.secrets.write(AccountTokens.key, '{not json');
    expect(await h.repo.load(), isNull);
    expect(await h.secrets.read(AccountTokens.key), isNull);
  });
}
