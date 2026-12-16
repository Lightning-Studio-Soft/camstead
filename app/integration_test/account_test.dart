import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// The optional account (ADR 0014) against a deployed cloud: the sign-ins
/// this phone offers, signing in with an email code, this phone in the
/// list, deleting the account, and a new sign-in with the same address
/// making a new account.
///
/// `--dart-define=CLOUD_URL=<dev ApiUrl>` and
/// `--dart-define=E2E_EMAIL_CODE=<SSM /camstead/dev/e2e/email_code>`: the
/// dev cloud signs in `@e2e.camstead.test` addresses with that code and
/// sends no email.
const _cloud = String.fromEnvironment('CLOUD_URL');
const _code = String.fromEnvironment('E2E_EMAIL_CODE');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('email sign-in, this phone listed, delete', (tester) async {
    expect(_cloud, isNotEmpty, reason: 'CLOUD_URL');
    expect(_code, hasLength(6), reason: 'E2E_EMAIL_CODE');
    final email =
        'qa-${DateTime.now().millisecondsSinceEpoch}@e2e.camstead.test';
    final defines = Env.fromDefines();
    await launchApp(
      tester,
      env: Env(
        name: 'e2e',
        devMenu: true,
        demoLiveEvents: false,
        cloudUrl: _cloud,
        googleServerClientId: defines.googleServerClientId,
        googleIosClientId: defines.googleIosClientId,
      ),
    );
    final sessions = GetIt.I<HubSessions>();
    if (!sessions.hasHub && !sessions.isDemo) await sessions.startDemo();
    GetIt.I<GoRouter>().go(AppRoutes.settings);
    await waitFor(tester, find.byKey(const Key('settings.account')));
    expect(find.text('Sign in'), findsOneWidget);
    await shot(tester, 'account_01_settings');

    await tester.tap(find.byKey(const Key('settings.account')));
    await waitFor(tester, find.byKey(const Key('account.email')));
    expect(find.byKey(const Key('account.google')), findsOneWidget);
    result(
      find.byKey(const Key('account.apple')).evaluate().isEmpty
          ? 'offers Google and email'
          : 'offers Apple, Google and email',
    );
    await shot(tester, 'account_02_sign_in');
    await tester.tap(find.byKey(const Key('account.email')));
    await waitFor(tester, find.byKey(const Key('email.address')));
    await tester.enterText(find.byKey(const Key('email.address')), email);
    await shot(tester, 'account_03_email');
    final sent = DateTime.now();
    await tester.tap(find.byKey(const Key('email.send')));
    await waitFor(tester, find.byKey(const Key('email.code')));
    result('code sent in ${DateTime.now().difference(sent).inMilliseconds} ms');
    await shot(tester, 'account_04_code');

    final verified = DateTime.now();
    await tester.enterText(find.byKey(const Key('email.code')), _code);
    await waitFor(tester, find.byKey(const Key('account.signedIn')));
    result(
      'signed in in ${DateTime.now().difference(verified).inMilliseconds} ms',
    );
    expect(find.text(email), findsOneWidget);
    await waitFor(tester, find.text('This phone'));
    result("this phone is in the account's list");
    await shot(tester, 'account_05_signed_in');

    await tester.tap(find.byKey(const Key('account.delete')));
    await waitFor(tester, find.byKey(const Key('account.deleteConfirm')));
    await shot(tester, 'account_06_delete');
    await tester.tap(find.byKey(const Key('account.deleteConfirm')));
    await waitFor(tester, find.byKey(const Key('account.signedOut')));
    result('account deleted; signed out');
    await shot(tester, 'account_07_deleted');

    // The cloud forgot the address: signing in again makes a new account.
    final repo = GetIt.I<AccountRepository>();
    expect((await repo.startEmail(email)).isOk, isTrue);
    final again = await repo.verifyEmail(email, _code);
    expect(again, isA<SignedIn>());
    expect((again as SignedIn).isNew, isTrue);
    result('the same address now makes a new account');
    expect((await repo.deleteAccount()).isOk, isTrue);
    result('cleaned up');
  });
}

void result(String line) => debugPrint('CAMSTEAD_RESULT $line');
