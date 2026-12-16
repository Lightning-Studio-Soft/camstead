import 'dart:async';
import 'dart:io';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/account/data/account_tokens.dart';
import 'package:camstead/features/account/data/browser_sign_in.dart';
import 'package:camstead/features/account/data/cloud_account_repository.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:clock/clock.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';

import 'account_fakes.dart';

const _cloud = 'https://api.mycamstead.com';

/// The browser, played here: GETs [url] without following redirects and
/// returns the status and `Location`.
Future<(int, String?)> _visit(Uri url) async {
  final http = HttpClient();
  try {
    final req = await http.getUrl(url);
    req.followRedirects = false;
    final res = await req.close();
    await res.drain<void>();
    return (res.statusCode, res.headers.value(HttpHeaders.locationHeader));
  } finally {
    http.close(force: true);
  }
}

/// The listener's address for [page]'s port.
Uri _callback(
  Uri page,
  Map<String, String> query, {
  String path = '/callback',
}) => Uri(
  scheme: 'http',
  host: '127.0.0.1',
  port: int.parse(page.queryParameters['port']!),
  path: path,
  queryParameters: query,
);

/// Secrets in order: the state, then the verifier.
String Function() _secrets(List<String> values) {
  final queue = [...values];
  return () => queue.removeAt(0);
}

const _state = '_vitbxkGwio7i-TDfkXCciEQ-R_kgHhDnQt0V-ddWHk';
const _verifier = 'dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk';
const _code = 'cSce6MsxCgzZLfX9jxwEHHISNAO6EliWnP54x43jR3I';

/// ADR 0111: Google and Apple on Camstead cloud's page, handed back to a
/// loopback listener (contracts/accounts.md → "Signing in on a computer").
void main() {
  group('the contract (browser_handoff.json)', () {
    final h = authFixture('browser_handoff.json');

    test('the page, the challenge and the last page', () {
      expect(pkceChallenge(h['verifier'] as String), h['challenge']);
      expect(
        browserSignInPage(
          cloud: h['cloud'] as String,
          provider: BrowserProvider.google,
          port: h['port'] as int,
          state: h['state'] as String,
          challenge: pkceChallenge(h['verifier'] as String),
        ).toString(),
        h['page'],
      );
      expect(
        browserSignInDone(
          cloud: '${h['cloud']}/',
          result: BrowserResult.done,
        ).toString(),
        h['done'],
      );
    });

    test('the hand-off and the cancel parse; nothing else does', () {
      final state = h['state'] as String;
      BrowserCallback? parse(String url, {String method = 'GET'}) =>
          parseBrowserCallback(
            method: method,
            uri: Uri.parse(url),
            state: state,
          );
      final code = parse(h['callback'] as String);
      expect(code, isA<BrowserCode>());
      expect((code! as BrowserCode).code, h['code']);
      expect(parse(h['cancelled'] as String), isA<BrowserCancelled>());
      // Another state, another method or path, a bad code, no code.
      final other = (h['callback'] as String).replaceFirst(state, 'x$state');
      expect(parse(other), isNull);
      expect(parse(h['callback'] as String, method: 'POST'), isNull);
      expect(
        parse((h['callback'] as String).replaceFirst('/callback', '/')),
        isNull,
      );
      expect(
        parse('http://127.0.0.1:53127/callback?state=$state&code=short'),
        isNull,
      );
      expect(parse('http://127.0.0.1:53127/callback?state=$state'), isNull);
      expect(
        parse('http://127.0.0.1:53127/callback?state=$state&error=denied'),
        isNull,
      );
    });

    test('the swap matches its fixture', () {
      expect(
        const BrowserHandOff(code: _code, verifier: _verifier).toJson(),
        authFixture('browser_exchange_request.json'),
      );
      expect(
        '${const BrowserHandOff(code: _code, verifier: _verifier)}',
        isNot(contains(_code)),
      );
    });

    test('new secrets are 32 random bytes, base64url', () {
      final a = newBrowserSecret();
      expect(a, matches(RegExp(r'^[A-Za-z0-9_-]{43}$')));
      expect(newBrowserSecret(), isNot(a));
    });
  });

  group('the listener', () {
    late List<Uri> pages;
    late Completer<Uri> opened;

    BrowserSignIn signIn({
      bool browser = true,
      Duration timeout = const Duration(minutes: 1),
    }) {
      pages = [];
      opened = Completer<Uri>();
      return BrowserSignIn(
        cloudUrl: _cloud,
        newSecret: _secrets([_state, _verifier]),
        timeout: timeout,
        openBrowser: (page) async {
          pages.add(page);
          opened.complete(page);
          return browser;
        },
      );
    }

    test('opens the page, takes the code with its state, swaps it, '
        'and sends the browser on', () async {
      final handOffs = <BrowserHandOff>[];
      final s = signIn();
      final out = s.signIn<String>(
        provider: BrowserProvider.apple,
        finish: (h) async {
          handOffs.add(h);
          return 'session';
        },
        succeeded: (r) => r == 'session',
      );
      final page = await opened.future;
      expect(page.origin, _cloud);
      expect(page.path, '/v1/auth/browser');
      expect(page.queryParameters['provider'], 'apple');
      expect(page.queryParameters['state'], _state);
      expect(page.queryParameters['challenge'], pkceChallenge(_verifier));
      expect(page.queryParameters.containsKey('verifier'), isFalse);

      // Not the path, then the wrong state: the wait goes on.
      expect((await _visit(_callback(page, {}, path: '/'))).$1, 404);
      final wrong = await _visit(
        _callback(page, {'state': 'x$_state', 'code': _code}),
      );
      expect(wrong, (303, '$_cloud/v1/auth/browser/done?result=expired'));

      final right = await _visit(
        _callback(page, {'state': _state, 'code': _code}),
      );
      expect(right, (303, '$_cloud/v1/auth/browser/done?result=done'));
      final result = await out;
      expect(result, isA<BrowserHandedOff<String>>());
      expect((result as BrowserHandedOff<String>).result, 'session');
      expect(handOffs.single.code, _code);
      expect(handOffs.single.verifier, _verifier);
      // The listener is gone.
      await expectLater(
        _visit(_callback(page, {'state': _state, 'code': _code})),
        throwsA(isA<SocketException>()),
      );
    });

    test('a refused swap shows "not signed in"; a second hand-off is '
        'too late', () async {
      final s = signIn();
      final swap = Completer<String>();
      final started = Completer<void>();
      final out = s.signIn<String>(
        provider: BrowserProvider.google,
        finish: (_) {
          started.complete();
          return swap.future;
        },
        succeeded: (r) => r == 'session',
      );
      final page = await opened.future;
      final first = _visit(_callback(page, {'state': _state, 'code': _code}));
      await started.future;
      // While the swap runs: Cancel waits for it, a second hand-off is
      // turned away.
      s.cancel();
      expect(await _visit(_callback(page, {'state': _state, 'code': _code})), (
        303,
        '$_cloud/v1/auth/browser/done?result=expired',
      ));
      swap.complete('invalid_code');
      expect(await first, (303, '$_cloud/v1/auth/browser/done?result=failed'));
      final result = await out;
      expect((result as BrowserHandedOff<String>).result, 'invalid_code');
    });

    test('the provider page cancelled: the app stops waiting', () async {
      final s = signIn();
      final out = s.signIn<String>(
        provider: BrowserProvider.apple,
        finish: (_) async => fail('nothing to swap'),
        succeeded: (_) => true,
      );
      final page = await opened.future;
      expect(
        await _visit(_callback(page, {'state': _state, 'error': 'cancelled'})),
        (303, '$_cloud/v1/auth/browser/done?result=cancelled'),
      );
      expect(await out, isA<BrowserSignInCancelled<String>>());
    });

    test('Cancel in the app closes the port', () async {
      final s = signIn();
      final out = s.signIn<String>(
        provider: BrowserProvider.google,
        finish: (_) async => fail('nothing to swap'),
        succeeded: (_) => true,
      );
      final page = await opened.future;
      s.cancel();
      expect(await out, isA<BrowserSignInCancelled<String>>());
      await expectLater(
        _visit(_callback(page, {'state': _state, 'code': _code})),
        throwsA(isA<SocketException>()),
      );
    });

    test('it ends on its own after the timeout', () async {
      final s = signIn(timeout: const Duration(milliseconds: 200));
      final out = await s.signIn<String>(
        provider: BrowserProvider.google,
        finish: (_) async => fail('nothing to swap'),
        succeeded: (_) => true,
      );
      expect(out, isA<BrowserSignInCancelled<String>>());
    });

    test('no browser: it fails at once', () async {
      final s = signIn(browser: false);
      final out = await s.signIn<String>(
        provider: BrowserProvider.google,
        finish: (_) async => fail('nothing to swap'),
        succeeded: (_) => true,
      );
      expect(out, isA<BrowserSignInFailed<String>>());
    });

    test('a new sign-in cancels the one waiting', () async {
      pages = [];
      final s = BrowserSignIn(
        cloudUrl: _cloud,
        openBrowser: (page) async {
          pages.add(page);
          return true;
        },
      );
      final first = s.signIn<String>(
        provider: BrowserProvider.google,
        finish: (_) async => 'one',
        succeeded: (_) => true,
      );
      while (pages.isEmpty) {
        await Future<void>.delayed(const Duration(milliseconds: 10));
      }
      final second = s.signIn<String>(
        provider: BrowserProvider.apple,
        finish: (_) async => 'two',
        succeeded: (_) => true,
      );
      expect(await first, isA<BrowserSignInCancelled<String>>());
      s.cancel();
      expect(await second, isA<BrowserSignInCancelled<String>>());
      // Each sign-in had its own state and verifier.
      expect(
        pages[0].queryParameters['state'],
        isNot(pages[1].queryParameters['state']),
      );
    });

    test('it listens on loopback only', () async {
      final s = signIn();
      final out = s.signIn<String>(
        provider: BrowserProvider.google,
        finish: (_) async => 'x',
        succeeded: (_) => true,
      );
      final page = await opened.future;
      final port = int.parse(page.queryParameters['port']!);
      final lan = [
        for (final i in await NetworkInterface.list(
          type: InternetAddressType.IPv4,
        ))
          ...i.addresses.where((a) => !a.isLoopback),
      ];
      for (final a in lan) {
        await expectLater(
          Socket.connect(a, port, timeout: const Duration(seconds: 2)),
          throwsA(isA<SocketException>()),
          reason: '$a',
        );
      }
      s.cancel();
      await out;
    });
  });

  group('the repository on a computer', () {
    late FakeCloud cloud;
    late CloudAccountRepository repo;
    late AccountTokens tokens;
    late Future<void> Function(Uri page) browser;
    late List<Map<String, dynamic>> providers;

    setUp(() {
      providers = [authFixture('browser_providers.json')];
      cloud = FakeCloud((req) {
        switch (req.path) {
          case '/v1/auth/browser/providers':
            return providers.isEmpty ? (503, null) : (200, providers.first);
          case '/v1/auth/browser/exchange':
            return (200, authFixture('session.json'));
        }
        return (404, null);
      });
      final dio = Dio(BaseOptions(baseUrl: _cloud))..httpClientAdapter = cloud;
      tokens = AccountTokens(
        secrets: MemorySecretStore(),
        refreshDio: dio,
        clock: Clock.fixed(DateTime.utc(2026, 10, 11, 12, 5)),
      );
      browser = (_) async {};
      repo = CloudAccountRepository(
        dio: dio,
        tokens: tokens,
        apple: FakeApple(),
        google: FakeGoogle(),
        browser: BrowserSignIn(
          cloudUrl: _cloud,
          newSecret: _secrets([_state, _verifier, _state, _verifier]),
          openBrowser: (page) async {
            unawaited(browser(page));
            return true;
          },
        ),
      );
    });

    test('offers what the cloud offers, asking once', () async {
      expect(repo.browserSignIn, isTrue);
      expect(await repo.appleAvailable(), isTrue);
      expect(await repo.googleAvailable(), isTrue);
      expect(
        cloud.requests.where((r) => r.path == '/v1/auth/browser/providers'),
        hasLength(1),
      );
      expect(cloud.requests.single.extra['auth'], isFalse);
    });

    test('offline: nothing offered, and it asks again later', () async {
      providers = [];
      expect(await repo.googleAvailable(), isFalse);
      providers = [
        {
          'providers': ['google'],
        },
      ];
      expect(await repo.googleAvailable(), isTrue);
      expect(await repo.appleAvailable(), isFalse);
    });

    test('signs in with the swapped code, without a bearer', () async {
      browser = (page) async {
        await _visit(_callback(page, {'state': _state, 'code': _code}));
      };
      final out = await repo.signInWithGoogle();
      expect(out, isA<SignedIn>());
      final swap = cloud.requests.singleWhere(
        (r) => r.path == '/v1/auth/browser/exchange',
      );
      expect(swap.data, authFixture('browser_exchange_request.json'));
      expect(swap.extra['auth'], isFalse);
      expect((await tokens.current())?.account.id, isNotNull);
    });

    test('a refused code is a failure the screen words', () async {
      cloud.handler = (req) => (
        400,
        {
          'error': {'code': 'invalid_code', 'message': 'That code expired'},
        },
      );
      browser = (page) async {
        await _visit(_callback(page, {'state': _state, 'code': _code}));
      };
      final out = await repo.signInWithApple();
      expect(out, isA<SignInFailed>());
      expect((out as SignInFailed).failure.code, 'invalid_code');
      expect(await tokens.current(), isNull);
    });

    test('Cancel ends it cancelled', () async {
      browser = (_) async {
        await Future<void>.delayed(const Duration(milliseconds: 50));
        repo.cancelSignIn();
      };
      expect(await repo.signInWithGoogle(), isA<SignInCancelled>());
      expect(
        cloud.requests.where((r) => r.path == '/v1/auth/browser/exchange'),
        isEmpty,
      );
    });

    test('no browser: a failure', () async {
      repo = CloudAccountRepository(
        dio: Dio(BaseOptions(baseUrl: _cloud))..httpClientAdapter = cloud,
        tokens: tokens,
        apple: FakeApple(),
        google: FakeGoogle(),
        browser: BrowserSignIn(
          cloudUrl: _cloud,
          openBrowser: (_) async => false,
        ),
      );
      final out = await repo.signInWithGoogle();
      expect((out as SignInFailed).failure.code, 'browser');
      expect(out.failure.kind, FailureKind.unknown);
    });
  });
}
