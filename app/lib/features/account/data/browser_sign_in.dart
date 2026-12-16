import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';

import 'package:camstead/core/links/links.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:crypto/crypto.dart';

/// Google and Apple sign-in on a computer (ADR 0111): Camstead cloud's page
/// in the system browser, handed back to this app on a loopback address,
/// so no OAuth secret ships in the app (root rule 10). Adapted from RP
/// Nowz's `browser_sign_in_io.dart` (the same studio's code).
///
/// 1. Listens on a free port of 127.0.0.1, never another interface.
/// 2. Opens `<cloud>/v1/auth/browser?provider&port&state&challenge`: a new
///    random state, and the S256 challenge of a new PKCE verifier that
///    never leaves the app ([browserSignInPage]).
/// 3. Waits for `GET /callback?state&code` (or `&error=cancelled`) with this
///    sign-in's state ([parseBrowserCallback]); anything else gets a 404 or
///    "expired" and the wait goes on.
/// 4. Swaps the code and the verifier for a session (`finish`) while the
///    browser waits, then sends the browser to the cloud's last page
///    ([browserSignInDone]).
///
/// One sign-in at a time (a new one cancels the last), cancellable until
/// the swap starts, and over after [timeout].
class BrowserSignIn {
  BrowserSignIn({
    required this.cloudUrl,
    Future<bool> Function(Uri page)? openBrowser,
    this.timeout = const Duration(minutes: 10),
    String Function()? newSecret,
  }) : _openBrowser = openBrowser ?? Links.openExternal,
       _newSecret = newSecret ?? newBrowserSecret;

  /// Camstead cloud (`Env.cloudUrl`): the page and the last page are its.
  final String cloudUrl;
  final Future<bool> Function(Uri page) _openBrowser;
  final String Function() _newSecret;

  /// How long the page may stay open.
  final Duration timeout;

  void Function()? _cancelPending;

  /// Signs in with [provider] in the browser. [finish] swaps the hand-off
  /// for the cloud's answer while the browser waits; the browser is then
  /// shown "signed in" when [succeeded] says so, "not signed in" otherwise.
  Future<BrowserSignInOutcome<R>> signIn<R>({
    required BrowserProvider provider,
    required Future<R> Function(BrowserHandOff handOff) finish,
    required bool Function(R result) succeeded,
  }) async {
    cancel();
    final HttpServer server;
    try {
      server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    } on SocketException catch (e) {
      return BrowserSignInFailed('listen: ${e.message}');
    }
    final state = _newSecret();
    final verifier = _newSecret();
    final done = Completer<BrowserSignInOutcome<R>>();
    var finishing = false;
    void end(BrowserSignInOutcome<R> outcome) {
      if (!done.isCompleted) done.complete(outcome);
    }

    // Once the swap has started, its answer decides (a cancel then would
    // leave a session saved behind the screen's back).
    void stop() {
      if (!finishing) end(const BrowserSignInCancelled());
    }

    _cancelPending = stop;

    Future<void> answer(HttpRequest request) async {
      final response = request.response
        ..headers.set(HttpHeaders.cacheControlHeader, 'no-store')
        ..headers.set('referrer-policy', 'no-referrer');
      Future<void> redirect(BrowserResult result) async {
        response
          ..statusCode = HttpStatus.seeOther
          ..headers.set(
            HttpHeaders.locationHeader,
            browserSignInDone(cloud: cloudUrl, result: result).toString(),
          );
        await response.close();
      }

      final callback = parseBrowserCallback(
        method: request.method,
        uri: request.uri,
        state: state,
      );
      if (callback == null || finishing || done.isCompleted) {
        if (request.uri.path == browserCallbackPath) {
          await redirect(BrowserResult.expired);
        } else {
          response.statusCode = HttpStatus.notFound;
          await response.close();
        }
        return;
      }
      switch (callback) {
        case BrowserCancelled():
          await redirect(BrowserResult.cancelled);
          end(const BrowserSignInCancelled());
        case BrowserCode(:final code):
          finishing = true;
          final result = await finish(
            BrowserHandOff(code: code, verifier: verifier),
          );
          await redirect(
            succeeded(result) ? BrowserResult.done : BrowserResult.failed,
          );
          end(BrowserHandedOff(result));
      }
    }

    final requests = server.listen((request) {
      unawaited(
        answer(request).catchError((Object e) async {
          // A broken request is the browser's: answer it so its tab doesn't
          // hang, and keep waiting.
          Log.w('account', 'browser sign-in: a request failed', e);
          try {
            request.response.statusCode = HttpStatus.badRequest;
            await request.response.close();
          } on Object {
            // Already answered.
          }
        }),
      );
    });
    final timer = Timer(timeout, stop);
    try {
      final page = browserSignInPage(
        cloud: cloudUrl,
        provider: provider,
        port: server.port,
        state: state,
        challenge: pkceChallenge(verifier),
      );
      Log.i('account', 'browser sign-in: ${provider.name}, waiting');
      if (!await _openBrowser(page)) {
        return const BrowserSignInFailed('no browser opened');
      }
      return await done.future;
    } finally {
      timer.cancel();
      _cancelPending = null;
      await requests.cancel();
      await server.close(force: true);
    }
  }

  /// Stops the sign-in that waits, if any: it ends cancelled.
  void cancel() => _cancelPending?.call();
}

/// The providers a computer signs in with in the browser.
enum BrowserProvider { google, apple }

/// What the cloud's last page says.
enum BrowserResult { done, failed, cancelled, expired }

/// The path the app listens on.
const browserCallbackPath = '/callback';

/// The cloud's page for a sign-in (`GET /v1/auth/browser`,
/// contracts/accounts.md).
Uri browserSignInPage({
  required String cloud,
  required BrowserProvider provider,
  required int port,
  required String state,
  required String challenge,
}) => Uri.parse('${_trimSlash(cloud)}/v1/auth/browser').replace(
  queryParameters: {
    'provider': provider.name,
    'port': '$port',
    'state': state,
    'challenge': challenge,
  },
);

/// Where the browser goes once the app has answered.
Uri browserSignInDone({required String cloud, required BrowserResult result}) =>
    Uri.parse('${_trimSlash(cloud)}/v1/auth/browser/done')
        .replace(queryParameters: {'result': result.name});

String _trimSlash(String s) =>
    s.endsWith('/') ? s.substring(0, s.length - 1) : s;

/// A new one-time secret: 32 random bytes, base64url without padding
/// (the state, the PKCE verifier).
String newBrowserSecret([Random? random]) {
  final source = random ?? Random.secure();
  return base64Url
      .encode(List<int>.generate(32, (_) => source.nextInt(256)))
      .replaceAll('=', '');
}

/// The S256 challenge of [verifier] (RFC 7636 §4.2).
String pkceChallenge(String verifier) => base64Url
    .encode(sha256.convert(ascii.encode(verifier)).bytes)
    .replaceAll('=', '');

/// What the app swaps for a session (`POST /v1/auth/browser/exchange`).
class BrowserHandOff {
  const BrowserHandOff({required this.code, required this.verifier});

  final String code;
  final String verifier;

  Map<String, dynamic> toJson() => {'code': code, 'verifier': verifier};

  @override
  String toString() => 'BrowserHandOff(…)';
}

/// What came back to the listener.
sealed class BrowserCallback {
  const BrowserCallback();
}

/// The cloud's one-time code.
final class BrowserCode extends BrowserCallback {
  const BrowserCode(this.code);
  final String code;
}

/// The person closed the provider's page.
final class BrowserCancelled extends BrowserCallback {
  const BrowserCancelled();
}

final _codePattern = RegExp(r'^[A-Za-z0-9_-]{43}$');

/// The hand-off in a request to the listener, or null when it isn't one:
/// a GET of [browserCallbackPath] with this sign-in's [state] (compared in
/// constant time) and a code, or `error=cancelled`.
BrowserCallback? parseBrowserCallback({
  required String method,
  required Uri uri,
  required String state,
}) {
  if (method != 'GET' || uri.path != browserCallbackPath) return null;
  final Map<String, String> q;
  try {
    q = uri.queryParameters;
  } on FormatException {
    return null;
  }
  if (!_sameSecret(q['state'] ?? '', state)) return null;
  final code = q['code'];
  if (code != null) {
    return _codePattern.hasMatch(code) ? BrowserCode(code) : null;
  }
  return q['error'] == 'cancelled' ? const BrowserCancelled() : null;
}

bool _sameSecret(String a, String b) {
  if (a.length != b.length) return false;
  var diff = 0;
  for (var i = 0; i < a.length; i++) {
    diff |= a.codeUnitAt(i) ^ b.codeUnitAt(i);
  }
  return diff == 0;
}

/// How a browser sign-in ended.
sealed class BrowserSignInOutcome<R> {
  const BrowserSignInOutcome();
}

/// The cloud handed over a code, and this is what swapping it gave
/// (`finish`), successful or not.
final class BrowserHandedOff<R> extends BrowserSignInOutcome<R> {
  const BrowserHandedOff(this.result);
  final R result;
}

/// The person stopped it (in the app or on the provider's page), or
/// nothing came back in time.
final class BrowserSignInCancelled<R> extends BrowserSignInOutcome<R> {
  const BrowserSignInCancelled();
}

/// It couldn't start: no browser opened, or no port to listen on.
final class BrowserSignInFailed<R> extends BrowserSignInOutcome<R> {
  const BrowserSignInFailed(this.reason);
  final String reason;
}
