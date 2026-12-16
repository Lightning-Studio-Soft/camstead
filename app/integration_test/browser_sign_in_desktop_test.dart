import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Google and Apple sign-in on a computer (ADR 0111) against a local
/// cloud (`camstead-cloud` with `CAMSTEAD_DEV=1`: the browser's clients
/// `local-google-browser` and `local.camstead.signin`, the fake provider's
/// ID tokens). Run on the desktop (`-d linux`) through
/// docs/qa/2026-10-26-desktop-clients/linux/shots.sh with
/// `--dart-define=CLOUD_URL=http://127.0.0.1:<port>`.
///
/// Headless there's no browser, and no Google or Apple account: the
/// journey is both. It opens the page the app asked for, signs in as the
/// fake provider (an ID token with the page's nonce), posts it back as
/// Google's button or Apple's form post would, and follows the cloud's
/// redirect to the app's own loopback listener, which swaps the code and
/// sends "the browser" to the cloud's last page. The app's listener, its
/// state check and the swap are the app's real code.
const _cloud = String.fromEnvironment('CLOUD_URL');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('Google and Apple in the browser, against a local cloud', (
    tester,
  ) async {
    expect(_cloud, isNotEmpty, reason: 'CLOUD_URL');
    final caps = PlatformCaps.current;
    result('platform ${caps.os.name} browser sign-in ${caps.browserSignIn}');
    expect(caps.browserSignIn, isTrue);
    await launchApp(
      tester,
      env: const Env(
        name: 'e2e',
        devMenu: true,
        demoLiveEvents: false,
        cloudUrl: _cloud,
      ),
    );
    // The browser, played by the journey.
    final pages = <Uri>[];
    Links.externalOpener = (uri) async {
      pages.add(uri);
      return true;
    };
    final sessions = GetIt.I<HubSessions>();
    if (!sessions.hasHub && !sessions.isDemo) await sessions.startDemo();
    final router = GetIt.I<GoRouter>()..go(AppRoutes.settings);
    await pumpFor(tester, const Duration(seconds: 1));
    router.go(AccountPaths.account);
    await waitFor(tester, find.byKey(const Key('account.google')));
    await waitFor(tester, find.byKey(const Key('account.apple')));
    result('a computer offers Apple, Google and email (from the cloud)');
    await shot(tester, '01_sign_in_options');

    // Google: the app opens the cloud's page and waits.
    await tapOn(tester, find.byKey(const Key('account.google')));
    await waitFor(tester, find.byKey(const Key('account.browserWait')));
    final google = pages.last;
    result(
      'opened ${google.path}?provider=${google.queryParameters['provider']}',
    );
    expect(google.toString(), startsWith('$_cloud/v1/auth/browser?'));
    expect(google.queryParameters.keys, [
      'provider',
      'port',
      'state',
      'challenge',
    ]);
    await shot(tester, '02_finish_in_browser');
    final html = await _get(google);
    expect(html.status, 200);
    final ticket = _between(html.body, 'name="ticket" value="', '"');
    final nonce = _between(html.body, 'data-nonce="', '"');
    final sub = 'google-desktop-${DateTime.now().millisecondsSinceEpoch}';
    final token = await _idToken({
      'provider': 'google',
      'aud': 'local-google-browser',
      'sub': sub,
      'nonce': nonce,
      'email': 'desk-$sub@example.com',
      'emailVerified': true,
      'name': 'Desk Google',
    });
    final back = await _post(Uri.parse('$_cloud/v1/auth/browser/google'), {
      'ticket': ticket,
      'credential': token,
    });
    expect(back.status, 303);
    final callback = Uri.parse(back.location!);
    result('the cloud sent the browser to ${callback.origin}${callback.path}');
    expect(callback.host, '127.0.0.1');
    expect(callback.port.toString(), google.queryParameters['port']);
    expect(callback.queryParameters['state'], google.queryParameters['state']);
    // The app's listener swaps the code, then sends the browser on.
    final last = await _get(callback);
    result('the app sent the browser to ${last.location}');
    expect(last.location, '$_cloud/v1/auth/browser/done?result=done');
    final done = await _get(Uri.parse(last.location!));
    expect(done.body, contains('Signed in'));
    await waitFor(tester, find.byKey(const Key('account.signedIn')));
    expect(find.text('Desk Google'), findsOneWidget);
    expect(find.text('Signed in with Google'), findsOneWidget);
    result('signed in with Google');
    await shot(tester, '03_signed_in_google');
    // The listener is gone; the code was used once.
    final again = await _get(callback)
        .then<Object>((r) => r.status, onError: (Object e) => e);
    expect(again, isA<SocketException>());
    result('the port is closed after the hand-off');
    await _deleteAccount(tester);

    // Cancel in the app: back to the buttons, the port closed.
    await tapOn(tester, find.byKey(const Key('account.google')));
    await waitFor(tester, find.byKey(const Key('account.browserWait')));
    final waiting = pages.last;
    await tapOn(tester, find.byKey(const Key('account.browserCancel')));
    await waitFor(tester, find.byKey(const Key('account.google')));
    final closed = await _get(
      Uri.parse('http://127.0.0.1:${waiting.queryParameters['port']}/callback'),
    ).then<Object>((r) => r.status, onError: (Object e) => e);
    expect(closed, isA<SocketException>());
    result('Cancel: back to the buttons, the port closed');

    // Apple: the page sends the browser to Apple; the person closes it.
    await tapOn(tester, find.byKey(const Key('account.apple')));
    await waitFor(tester, find.byKey(const Key('account.browserWait')));
    expect(find.text('Sign in with Apple there.'), findsOneWidget);
    var apple = await _toApple(pages.last);
    final cancelled = await _post(Uri.parse(apple['redirect_uri']!), {
      'state': apple['state']!,
      'error': 'user_cancelled_authorize',
    });
    final cancelledLast = await _get(Uri.parse(cancelled.location!));
    expect(
      cancelledLast.location,
      '$_cloud/v1/auth/browser/done?result=cancelled',
    );
    await waitFor(tester, find.byKey(const Key('account.apple')));
    result("closed on Apple's page: the app stopped waiting");

    // Apple again, signing in this time (the name the first time only).
    await tapOn(tester, find.byKey(const Key('account.apple')));
    await waitFor(tester, find.byKey(const Key('account.browserWait')));
    await shot(tester, '04_finish_in_browser_apple');
    apple = await _toApple(pages.last);
    final asub = 'apple-desktop-${DateTime.now().millisecondsSinceEpoch}';
    final appleToken = await _idToken({
      'provider': 'apple',
      'aud': apple['client_id'],
      'sub': asub,
      'nonce': apple['nonce'],
      'email': '$asub@privaterelay.appleid.com',
      'emailVerified': true,
    });
    final posted = await _post(Uri.parse(apple['redirect_uri']!), {
      'state': apple['state']!,
      'id_token': appleToken,
      'user': jsonEncode({
        'name': {'firstName': 'Ada', 'lastName': 'Desk'},
      }),
    });
    expect(posted.status, 303);
    expect(Uri.parse(posted.location!).host, '127.0.0.1');
    final appleLast = await _get(Uri.parse(posted.location!));
    expect(appleLast.location, '$_cloud/v1/auth/browser/done?result=done');
    await waitFor(tester, find.byKey(const Key('account.signedIn')));
    expect(find.text('Ada Desk'), findsOneWidget);
    expect(find.text('Signed in with Apple'), findsOneWidget);
    result('signed in with Apple, on Linux');
    await shot(tester, '05_signed_in_apple');
    await _deleteAccount(tester);
  });
}

Future<void> _deleteAccount(WidgetTester tester) async {
  await tapOn(tester, find.byKey(const Key('account.delete')));
  await waitFor(tester, find.byKey(const Key('account.deleteConfirm')));
  await tester.tap(find.byKey(const Key('account.deleteConfirm')));
  await waitFor(tester, find.byKey(const Key('account.signedOut')));
  result('account deleted');
}

typedef _Answer = ({int status, String? location, String body});

/// A browser's GET, redirects not followed.
Future<_Answer> _get(Uri url) async {
  final http = HttpClient();
  try {
    final req = await http.getUrl(url);
    req.followRedirects = false;
    final res = await req.close();
    return (
      status: res.statusCode,
      location: res.headers.value(HttpHeaders.locationHeader),
      body: await res.transform(utf8.decoder).join(),
    );
  } finally {
    http.close(force: true);
  }
}

/// A browser's form post, redirects not followed.
Future<_Answer> _post(Uri url, Map<String, String> form) async {
  final http = HttpClient();
  try {
    final req = await http.postUrl(url);
    req.followRedirects = false;
    req.headers.contentType = ContentType(
      'application',
      'x-www-form-urlencoded',
    );
    req.write(Uri(queryParameters: form).query);
    final res = await req.close();
    return (
      status: res.statusCode,
      location: res.headers.value(HttpHeaders.locationHeader),
      body: await res.transform(utf8.decoder).join(),
    );
  } finally {
    http.close(force: true);
  }
}

/// The fake provider's ID token (`/_local/id-token`).
Future<String> _idToken(Map<String, Object?> claims) async {
  final http = HttpClient();
  try {
    final req = await http.postUrl(Uri.parse('$_cloud/_local/id-token'));
    req.headers.contentType = ContentType.json;
    req.write(jsonEncode(claims));
    final res = await req.close();
    final body = jsonDecode(await res.transform(utf8.decoder).join()) as Map;
    return body['idToken'] as String;
  } finally {
    http.close(force: true);
  }
}

/// Opens the app's Apple page: the cloud sends the browser to Apple's.
/// Apple's query (client, return URL, the ticket as state, the nonce).
Future<Map<String, String>> _toApple(Uri page) async {
  final r = await _get(page);
  expect(r.status, 303);
  final apple = Uri.parse(r.location!);
  expect(apple.origin, 'https://appleid.apple.com');
  expect(apple.queryParameters['response_mode'], 'form_post');
  return apple.queryParameters;
}

/// A line for the QA's results.txt (shots.sh).
void result(String line) => debugPrint('CAMSTEAD_RESULT $line');

String _between(String s, String start, String end) {
  final from = s.indexOf(start) + start.length;
  return s.substring(from, s.indexOf(end, from));
}
