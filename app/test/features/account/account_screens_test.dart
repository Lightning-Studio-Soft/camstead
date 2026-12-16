import 'dart:async';

import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/account/presentation/cubit/email_sign_in_cubit.dart';
import 'package:camstead/features/account/presentation/screens/account_screen.dart';
import 'package:camstead/features/account/presentation/screens/email_sign_in_screen.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/about_screen.dart';
import 'package:camstead/features/settings/presentation/screens/settings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';
import '../plans/plans_fakes.dart';
import 'account_fakes.dart';

Future<void> frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

void main() {
  late FakeAccountRepository repo;
  late AccountCubit cubit;
  late List<Uri> opened;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
    GetIt.I.registerSingleton<PlansCubit>(SeededPlans(plansState()));
    repo = FakeAccountRepository();
    cubit = AccountCubit(repository: repo);
    opened = [];
    Links.opener = (uri) async {
      opened.add(uri);
      return true;
    };
  });
  tearDown(() async {
    await cubit.close();
    await GetIt.I.reset();
  });

  Future<void> pumpAccount(WidgetTester tester) async {
    tester.view
      ..physicalSize = const Size(1170, 2532)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      themedApp(
        const AccountView(),
        providers: [BlocProvider<AccountCubit>.value(value: cubit)],
      ),
    );
    await frames(tester);
  }

  testWidgets('signed out: Apple, Google and email, and the terms', (
    tester,
  ) async {
    await cubit.load();
    await pumpAccount(tester);
    expect(find.byKey(const Key('account.apple')), findsOneWidget);
    expect(find.byKey(const Key('account.google')), findsOneWidget);
    expect(find.byKey(const Key('account.email')), findsOneWidget);
    // Clickwrap: the terms line sits right above the first button.
    final line = tester.getRect(find.byKey(const Key('terms.line')));
    final first = tester.getRect(find.byKey(const Key('account.apple')));
    expect(line.bottom, lessThanOrEqualTo(first.top));
    expect(first.top - line.bottom, lessThan(40));
    await tester.tapOnText(find.textRange.ofSubstring('Terms of Service'));
    await tester.tapOnText(find.textRange.ofSubstring('Privacy Policy'));
    expect(opened, [SiteLinks.terms, SiteLinks.privacy]);
  });

  testWidgets('no Apple button where Apple sign-in is unavailable', (
    tester,
  ) async {
    repo
      ..apple = false
      ..google = false;
    await cubit.load();
    await pumpAccount(tester);
    expect(find.byKey(const Key('account.apple')), findsNothing);
    expect(find.byKey(const Key('account.google')), findsNothing);
    expect(find.byKey(const Key('account.email')), findsOneWidget);
  });

  testWidgets('Continue with Apple signs in and shows the account', (
    tester,
  ) async {
    await cubit.load();
    await pumpAccount(tester);
    await tester.tap(find.byKey(const Key('account.apple')));
    await frames(tester);
    expect(repo.calls, contains('apple'));
    expect(find.text('Signed in'), findsOneWidget);
    expect(find.byKey(const Key('account.signedIn')), findsOneWidget);
    expect(find.text('Sam'), findsOneWidget);
    expect(find.text('Signed in with Apple'), findsOneWidget);
    // Signing in loads the account's phones too.
    expect(find.text('This device'), findsOneWidget);
  });

  // ADR 0111: on a computer Google and Apple finish in the browser.
  testWidgets('a computer: "Finish in your browser" until Cancel', (
    tester,
  ) async {
    repo.browserSignIn = true;
    await cubit.load();
    await pumpAccount(tester);
    await tester.tap(find.byKey(const Key('account.google')));
    await frames(tester);
    expect(find.byKey(const Key('account.browserWait')), findsOneWidget);
    expect(find.text('Finish in your browser'), findsOneWidget);
    expect(find.text('Sign in with Google there.'), findsOneWidget);
    expect(find.byKey(const Key('account.buttons')), findsNothing);
    await tester.tap(find.byKey(const Key('account.browserCancel')));
    await frames(tester);
    expect(repo.cancels, 1);
    expect(find.byKey(const Key('account.browserWait')), findsNothing);
    expect(find.byKey(const Key('account.google')), findsOneWidget);
    // Cancelled is not an error.
    expect(find.text("Couldn't sign in. Try again."), findsNothing);

    // Apple: its own words; the browser hands over and it signs in.
    repo.hold = Completer<void>();
    await tester.tap(find.byKey(const Key('account.apple')));
    await frames(tester);
    expect(find.text('Sign in with Apple there.'), findsOneWidget);
    repo.hold!.complete();
    await frames(tester);
    expect(find.byKey(const Key('account.signedIn')), findsOneWidget);
  });

  testWidgets('no browser opened: says so', (tester) async {
    repo.googleOutcome = const SignInFailed(
      AppFailure(FailureKind.unknown, code: 'browser'),
    );
    await cubit.load();
    await pumpAccount(tester);
    await tester.tap(find.byKey(const Key('account.google')));
    await frames(tester);
    expect(find.text("Couldn't open your browser."), findsOneWidget);
  });

  testWidgets('a failed sign-in says so and stays signed out', (tester) async {
    repo.googleOutcome = const SignInFailed(
      AppFailure(FailureKind.unknown, code: 'provider'),
    );
    await cubit.load();
    await pumpAccount(tester);
    await tester.tap(find.byKey(const Key('account.google')));
    await frames(tester);
    expect(find.text("Couldn't sign in. Try again."), findsOneWidget);
    expect(find.byKey(const Key('account.signedOut')), findsOneWidget);
  });

  testWidgets('signed in: phones, signing one out, then this phone', (
    tester,
  ) async {
    repo.stored = sam;
    await cubit.load();
    await pumpAccount(tester);
    expect(find.text('This device'), findsOneWidget);
    expect(find.text('Pixel 9'), findsOneWidget);
    expect(find.text('Active 2 h ago'), findsOneWidget);
    await tester.tap(find.byKey(const Key('account.device.s2.signOut')));
    await frames(tester);
    expect(repo.calls, contains('signOutDevice s2'));
    expect(find.text('Pixel 9'), findsNothing);
    await tester.tap(find.byKey(const Key('account.signOut')));
    await frames(tester);
    expect(find.text('Signed out'), findsOneWidget);
    expect(find.byKey(const Key('account.signedOut')), findsOneWidget);
  });

  testWidgets('delete asks first, then deletes and signs out', (tester) async {
    repo.stored = sam;
    await cubit.load();
    await pumpAccount(tester);
    await tester.tap(find.byKey(const Key('account.delete')));
    await frames(tester);
    expect(find.text('Delete your account?'), findsOneWidget);
    await tester.tap(find.byKey(const Key('account.deleteConfirm')));
    await frames(tester);
    expect(repo.calls, contains('delete'));
    expect(find.text('Account deleted'), findsOneWidget);
    expect(find.byKey(const Key('account.signedOut')), findsOneWidget);
  });

  testWidgets('delete offline keeps the account and says why', (tester) async {
    repo
      ..stored = sam
      ..deleteResult = const Err(AppFailure(FailureKind.offline));
    await cubit.load();
    await pumpAccount(tester);
    await tester.tap(find.byKey(const Key('account.delete')));
    await frames(tester);
    await tester.tap(find.byKey(const Key('account.deleteConfirm')));
    await frames(tester);
    expect(find.byKey(const Key('account.signedIn')), findsOneWidget);
    expect(find.text("Can't reach Camstead right now"), findsOneWidget);
  });

  testWidgets('email: address, code, back signed in', (tester) async {
    tester.view
      ..physicalSize = const Size(1170, 2532)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await cubit.load();
    bool? popped;
    await tester.pumpWidget(
      themedApp(
        Builder(
          builder: (context) => Center(
            child: TextButton(
              key: const Key('open'),
              onPressed: () async {
                popped = await Navigator.of(context).push<bool>(
                  MaterialPageRoute(
                    builder: (_) => MultiBlocProvider(
                      providers: [
                        BlocProvider<AccountCubit>.value(value: cubit),
                        BlocProvider(
                          create: (_) => EmailSignInCubit(repository: repo),
                        ),
                      ],
                      child: const EmailSignInView(),
                    ),
                  ),
                );
              },
              child: const Text('open'),
            ),
          ),
        ),
      ),
    );
    await tester.tap(find.byKey(const Key('open')));
    await frames(tester);
    await tester.enterText(find.byKey(const Key('email.address')), 'sam@');
    await tester.tap(find.byKey(const Key('email.send')));
    await frames(tester);
    expect(find.text('Check the email address.'), findsOneWidget);
    await tester.enterText(
      find.byKey(const Key('email.address')),
      'sam@example.com',
    );
    await tester.tap(find.byKey(const Key('email.send')));
    await frames(tester);
    expect(find.text('We sent a code to sam@example.com.'), findsOneWidget);
    await tester.enterText(find.byKey(const Key('email.code')), '000000');
    await frames(tester);
    expect(find.text("That code didn't work."), findsOneWidget);
    await tester.enterText(find.byKey(const Key('email.code')), '123456');
    await frames(tester);
    expect(popped, isTrue);
    expect(cubit.state.account, sam);
    expect(find.text('Signed in'), findsOneWidget);
    // The resend cooldown timer is cancelled with the screen.
    await frames(tester, 2);
  });

  group('Settings', () {
    late ThemeCubit themes;

    setUp(() async {
      themes = await themeCubit(await LocalPrefs.open());
    });
    tearDown(() => themes.close());

    testWidgets('Account shows only in builds with a cloud', (tester) async {
      Future<void> pump() async {
        await tester.pumpWidget(
          themedApp(
            const SettingsScreen(),
            providers: [BlocProvider<ThemeCubit>.value(value: themes)],
          ),
        );
        await frames(tester);
      }

      await pump();
      expect(find.byKey(const Key('settings.account')), findsNothing);

      GetIt.I
        ..unregister<Env>()
        ..registerSingleton<Env>(
          const Env(
            name: 'test',
            devMenu: true,
            demoLiveEvents: false,
            cloudUrl: 'https://api.example',
          ),
        )
        ..registerSingleton<AccountCubit>(cubit);
      await tester.pumpWidget(const SizedBox());
      await pump();
      expect(find.byKey(const Key('settings.account')), findsOneWidget);
      expect(find.text('Sign in'), findsOneWidget);
      await cubit.signedIn(sam);
      await frames(tester, 2);
      expect(find.text('sam@example.com'), findsOneWidget);
    });

    testWidgets('About links to the privacy policy, terms and support', (
      tester,
    ) async {
      tester.view
        ..physicalSize = const Size(1170, 2532)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(themedApp(const AboutScreen()));
      await frames(tester);
      for (final k in ['about.privacy', 'about.terms', 'about.support']) {
        await tester.tap(find.byKey(Key(k)));
      }
      expect(opened, [SiteLinks.privacy, SiteLinks.terms, SiteLinks.support]);
      expect(find.byKey(const Key('about.mark')), findsOneWidget);
    });
  });
}
