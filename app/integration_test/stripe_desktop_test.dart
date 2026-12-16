import 'dart:async';
import 'dart:io';

import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Stripe Checkout on a computer (ADR 0110) against a local cloud's fake
/// Stripe (`cd cloud && make local`, contracts/purchases.md → Local
/// development). Run on the desktop (`-d linux`) through
/// docs/qa/2026-10-26-desktop-clients/linux/shots.sh with
/// `--dart-define=CLOUD_URL=http://127.0.0.1:<port>` and
/// `--dart-define=E2E_EMAIL_CODE=424242`:
/// - signs in with an email code (a fresh `@e2e.camstead.test` address);
/// - Try free on Plus monthly: the app asks the cloud for Checkout and
///   opens it. Headless there's no browser, so the journey is the
///   browser: it opens the fake's page (which pays, and sends the webhook
///   through the cloud's real handler) and reads where Stripe sends it
///   back (mycamstead.com/plus/done);
/// - the done page's "Open Camstead" link: the app's own binary started
///   again with `camstead://plans`, as the desktop's URL handler would,
///   which hands the link to the running app over D-Bus (app_links);
/// - Plus shows in its free month, from the cloud;
/// - a top-up, back by the window coming forward (the app's lifecycle);
/// - Manage opens the portal; a second Plus is refused (it renews here);
/// - Extra relay, left on Stripe's cancel page (`checkout=canceled`).
/// Then the account is deleted.
const _cloud = String.fromEnvironment('CLOUD_URL');
const _code = String.fromEnvironment('E2E_EMAIL_CODE');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('Plus through Stripe Checkout, against the fake Stripe', (
    tester,
  ) async {
    expect(_cloud, isNotEmpty, reason: 'CLOUD_URL');
    expect(_code, hasLength(6), reason: 'E2E_EMAIL_CODE');
    final caps = PlatformCaps.current;
    result('platform ${caps.os.name} stripe ${caps.stripeCheckout}');
    expect(caps.stripeCheckout, isTrue);
    await launchApp(
      tester,
      env: const Env(
        name: 'e2e',
        devMenu: true,
        demoLiveEvents: false,
        cloudUrl: _cloud,
      ),
    );
    // The browser, played by the journey (there is none headless).
    final pages = <Uri>[];
    Links.externalOpener = (uri) async {
      pages.add(uri);
      return true;
    };
    final sessions = GetIt.I<HubSessions>();
    if (!sessions.hasHub && !sessions.isDemo) await sessions.startDemo();
    final router = GetIt.I<GoRouter>()..go(AppRoutes.settings);
    await pumpFor(tester, const Duration(seconds: 1));

    // Sign in with the local cloud's code.
    final email =
        'stripe-${DateTime.now().millisecondsSinceEpoch}@e2e.camstead.test';
    router.go(AccountPaths.account);
    await waitFor(tester, find.byKey(const Key('account.email')));
    await tapOn(tester, find.byKey(const Key('account.email')));
    await waitFor(tester, find.byKey(const Key('email.address')));
    await tester.enterText(find.byKey(const Key('email.address')), email);
    await tester.tap(find.byKey(const Key('email.send')));
    await waitFor(tester, find.byKey(const Key('email.code')));
    await tester.enterText(find.byKey(const Key('email.code')), _code);
    await waitFor(tester, find.byKey(const Key('account.signedIn')));
    result('signed in as a new account');

    // Settings → Plus, on a computer.
    router.go(AppRoutes.settings);
    unawaited(router.push<void>(AppRoutes.plus));
    await waitFor(tester, find.byKey(const Key('plans.refresh')));
    final plans = GetIt.I<PlansCubit>();
    expect(plans.state.store, PurchaseStore.stripe);
    expect(find.byKey(const Key('plans.restore')), findsNothing);
    expect(find.byKey(const Key('plans.manage')), findsNothing);
    result('Plus shows Refresh, no Restore, no Manage yet');
    await shot(tester, '01_plus_free');

    /// The Plus page from its top (a tap scrolled it), for a screenshot.
    Future<void> top() async {
      tester
          .state<ScrollableState>(
            find
                .descendant(
                  of: find.byKey(const Key('plans.list')),
                  matching: find.byType(Scrollable),
                )
                .first,
          )
          .position
          .jumpTo(0);
      await tester.pump();
    }

    // Try free: Checkout opens in "the browser".
    await tapOn(
      tester,
      find.descendant(
        of: find.byKey(const Key('plans.monthly')),
        matching: find.text('Try free'),
      ),
    );
    await waitFor(tester, find.byKey(const Key('plans.checkout')));
    final checkout = pages.last;
    result('Checkout opened: ${checkout.path}');
    expect(checkout.path, startsWith('/_local/stripe/checkout/'));
    await top();
    await shot(tester, '02_finish_in_browser');

    // The browser pays and is sent back.
    final back = await browse(checkout);
    result('the browser went back to $back');
    expect(back, 'https://mycamstead.com/plus/done');
    // Still waiting: the app hasn't been told yet.
    await pumpFor(tester, const Duration(seconds: 1));
    expect(find.byKey(const Key('plans.checkout')), findsOneWidget);

    // The done page's "Open Camstead": a second launch hands the link over.
    final handed = await Process.run(Platform.resolvedExecutable, [
      'camstead://plans',
    ]);
    result('second launch with camstead://plans exited ${handed.exitCode}');
    await waitUntil(
      tester,
      'Plus from the link',
      () => plans.state.checkout == null,
      timeout: const Duration(seconds: 30),
    );
    final e = plans.state.shown;
    result('plan ${e.plan.name} ${e.state.name} store ${e.store?.name}');
    expect(
      (e.plan, e.state, e.store),
      (Plan.plus, PlanState.trial, PlanStore.stripe),
    );
    await waitFor(tester, find.text("Thanks, you're all set"));
    expect(find.byKey(const Key('plans.manage')), findsOneWidget);
    await top();
    await shot(tester, '03_plus_trial', before: Duration.zero);
    await pumpFor(tester, const Duration(seconds: 4));

    // A top-up: back by the window coming forward.
    await tapOn(tester, find.byKey(const Key('plans.topup')));
    await waitFor(tester, find.byKey(const Key('plans.checkout')));
    await browse(pages.last);
    tester.binding
      ..handleAppLifecycleStateChanged(AppLifecycleState.inactive)
      ..handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    await waitUntil(
      tester,
      'the top-up on focus',
      () => plans.state.checkout == null,
      timeout: const Duration(seconds: 30),
    );
    result(
      'top-up: ${plans.state.shown.relay.topupBytes ~/ 1000000000} GB left',
    );
    expect(plans.state.shown.relay.topupBytes, 10000000000);
    await waitFor(tester, find.text('Never expires, 10 GB left'));
    await top();
    await shot(tester, '04_topup');
    await pumpFor(tester, const Duration(seconds: 4));

    // Manage: the portal, and back to mycamstead.com/plus.
    await tapOn(tester, find.byKey(const Key('plans.manage')));
    await pumpFor(tester, const Duration(seconds: 2));
    final portal = pages.last;
    result('Manage opened ${portal.path}');
    expect(portal.path, '/_local/stripe/portal');
    result('the portal went back to ${await browse(portal)}');

    // Yearly while monthly renews here: the cloud refuses (409 conflict).
    await tapOn(
      tester,
      find.descendant(
        of: find.byKey(const Key('plans.yearly')),
        matching: find.text('Switch'),
      ),
    );
    await waitFor(tester, find.text('You have this already'));
    result('a second Plus: "You have this already", with Manage');
    await top();
    await shot(tester, '05_already_yours', before: Duration.zero);
    await pumpFor(tester, const Duration(seconds: 5));

    // Extra relay, then Stripe's cancel page.
    final pagesBefore = pages.length;
    await tapOn(tester, find.byKey(const Key('plans.extra.25')));
    await waitFor(tester, find.byKey(const Key('plans.checkout')));
    expect(pages, hasLength(pagesBefore + 1));
    await Process.run(Platform.resolvedExecutable, [
      'camstead://plans?checkout=canceled',
    ]);
    await waitUntil(
      tester,
      'the cancel link',
      () => plans.state.checkout == null,
      timeout: const Duration(seconds: 30),
    );
    expect(plans.state.shown.relay.extraBytes, 0);
    result('Extra relay left on the cancel page: no longer waiting');
    await top();
    await shot(tester, '06_canceled');

    // Clean up: the account goes (its Stripe purchases stay in the fake).
    router.go(AccountPaths.account);
    await waitFor(tester, find.byKey(const Key('account.delete')));
    await tapOn(tester, find.byKey(const Key('account.delete')));
    await waitFor(tester, find.byKey(const Key('account.deleteConfirm')));
    expect(
      find.text("Cancel your plan first. Deleting doesn't stop it."),
      findsOneWidget,
    );
    result('the delete sheet says to cancel the plan first');
    await shot(tester, '07_delete');
    await tester.tap(find.byKey(const Key('account.deleteConfirm')));
    await waitFor(tester, find.byKey(const Key('account.signedOut')));
    result('account deleted');
  });
}

/// What a browser does with a fake Stripe page: open it (the fake pays, or
/// shows the portal) and read where it sends the browser back.
Future<String?> browse(Uri page) async {
  final client = HttpClient();
  try {
    final req = await client.getUrl(page);
    req.followRedirects = false;
    final res = await req.close();
    await res.drain<void>();
    return res.headers.value(HttpHeaders.locationHeader);
  } finally {
    client.close();
  }
}

void result(String line) => debugPrint('CAMSTEAD_RESULT $line');
