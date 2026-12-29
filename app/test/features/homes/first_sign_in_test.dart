import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/nearby_hubs.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/homes_paths.dart';
import 'package:camstead/features/homes/presentation/cubit/ask_home_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/homes_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/hub_link_cubit.dart';
import 'package:camstead/features/homes/presentation/screens/first_sign_in_screen.dart';
import 'package:camstead/features/hub_setup/hub_setup_paths.dart';
import 'package:camstead/features/pairing/presentation/cubit/phone_setup_cubit.dart';
import 'package:camstead/features/pairing/presentation/screens/welcome_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';
import '../account/account_fakes.dart';
import '../onboarding/setup_guide_cubit_test.dart' show RealHome;
import 'homes_fakes.dart';

/// The first run's question (ADR 0126): asked once, never needed.
void main() {
  late FakeHomesRepository homes;
  late SeededAccount account;
  late RealHome hub;
  late List<String> opened;
  late List<bool> answers;
  final home = fixtureHomes.single;

  PairedHub paired({HubRole role = HubRole.owner}) => PairedHub(
    id: home.hubId,
    name: home.name,
    addresses: const [],
    fingerprint: home.certFingerprint,
    publicKey: home.publicKey,
    deviceId: 'd1',
    role: role,
    pairedAt: testNow,
  );

  Future<void> register({
    String cloudUrl = 'https://api.example',
    AccountState state = const AccountState(loaded: true),
    HubRole role = HubRole.owner,
  }) async {
    SharedPreferences.setMockInitialValues({});
    hub = RealHome(role: role);
    await registerScreenDeps(openHub: (_) => hub);
    account = SeededAccount(state);
    homes = FakeHomesRepository()..homeList = const Ok([]);
    opened = [];
    answers = [];
    GetIt.I
      ..unregister<Env>()
      ..registerSingleton<Env>(
        Env(
          name: 'test',
          devMenu: true,
          demoLiveEvents: false,
          cloudUrl: cloudUrl,
        ),
      )
      ..registerSingleton<AccountCubit>(account)
      ..registerFactory<HomesCubit>(
        () => HomesCubit(
          homes: homes,
          rejoin: (h) async {
            await GetIt.I<HubSessions>().addPaired(paired(role: role), 't');
            return Ok(paired(role: role));
          },
          pairedIds: () => GetIt.I<HubSessions>().hubs.map((h) => h.id),
        ),
      )
      ..registerFactoryParam<HubLinkCubit, RealHome, void>(
        (h, _) => HubLinkCubit(
          hub: h,
          homes: homes,
          account: () async => account.state.account,
        ),
      );
  }

  tearDown(GetIt.I.reset);

  Future<void> frames(WidgetTester t, [int n = 10]) async {
    for (var i = 0; i < n; i++) {
      await t.pump(const Duration(milliseconds: 100));
    }
  }

  /// [start] at `/`, the question itself, and markers where it may lead.
  Future<void> open(WidgetTester tester, Widget start) async {
    tester.view
      ..physicalSize = const Size(1170, 2532)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    GoRoute marker(String path) => GoRoute(
      path: path,
      builder: (_, _) {
        opened.add(path);
        return Scaffold(body: Text('at $path'));
      },
    );
    final router = GoRouter(
      routes: [
        GoRoute(path: '/', builder: (_, _) => start),
        GoRoute(
          path: HomesPaths.firstSignIn,
          builder: (_, s) =>
              FirstSignInScreen(paired: s.uri.queryParameters['paired'] == '1'),
        ),
        marker(HubSetupPaths.root),
        marker(AppRoutes.cameras),
        marker(HomesPaths.firstSignInEmail),
        marker(HomesPaths.restore),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(themedRouterApp(router));
    await frames(tester);
  }

  Widget asker({bool paired = false}) => Builder(
    builder: (context) => Scaffold(
      body: TextButton(
        onPressed: () async =>
            answers.add(await offerSignIn(context, paired: paired)),
        child: const Text('go'),
      ),
    ),
  );

  Future<void> go(WidgetTester tester) async {
    await tester.tap(find.text('go'));
    await frames(tester);
  }

  testWidgets('Get started asks on the way, Not now goes on, asked once', (
    tester,
  ) async {
    await register();
    // A phone that can't run the hub: Get started is Set up a hub.
    GetIt.I
      ..unregister<PhoneHub>()
      ..registerSingleton<PhoneHub>(FakePhoneHub(unsupported: true));
    await open(
      tester,
      BlocProvider(
        create: (_) => PhoneSetupCubit(
          phoneHub: GetIt.I<PhoneHub>(),
          sessions: GetIt.I<HubSessions>(),
          pair: (_) async => throw UnimplementedError(),
        ),
        child: const WelcomeView(),
      ),
    );
    final start = find.byKey(const Key('welcome.start'));
    await tester.ensureVisible(start);
    await tester.tap(start);
    await frames(tester);
    expect(find.text('Want to sign in?'), findsOneWidget);
    expect(opened, isEmpty);
    await tester.tap(find.byKey(const Key('firstSignIn.notNow')));
    await frames(tester);
    expect(opened, [HubSetupPaths.root]);
    expect(GetIt.I<LocalPrefs>().getBool(LocalPrefs.kSignInOffered), isTrue);

    GoRouter.of(tester.element(find.text('at ${HubSetupPaths.root}'))).pop();
    await frames(tester);
    await tester.ensureVisible(start);
    await tester.tap(start);
    await frames(tester);
    expect(find.text('Want to sign in?'), findsNothing);
    expect(opened, hasLength(2), reason: 'straight on');
  });

  testWidgets('the first page says Sign in, also once the question was asked', (
    tester,
  ) async {
    Widget welcome() => BlocProvider(
      create: (_) => PhoneSetupCubit(
        phoneHub: GetIt.I<PhoneHub>(),
        sessions: GetIt.I<HubSessions>(),
        pair: (_) async => throw UnimplementedError(),
      ),
      child: const WelcomeView(),
    );
    final button = find.byKey(const Key('welcome.restore'));
    Finder says(String label) =>
        find.descendant(of: button, matching: find.text(label));

    await register();
    await GetIt.I<LocalPrefs>().setBool(LocalPrefs.kSignInOffered, value: true);
    await open(tester, welcome());
    expect(says('Sign in'), findsOneWidget);
    await tester.ensureVisible(button);
    await tester.tap(button);
    await frames(tester);
    expect(opened, [HomesPaths.restore]);

    // Signed in already: the same button opens the homes.
    GoRouter.of(tester.element(find.text('at ${HomesPaths.restore}'))).pop();
    await frames(tester);
    account.push(AccountState(loaded: true, account: sam));
    await frames(tester);
    expect(says('Your homes'), findsOneWidget);
    expect(find.text('Sign in'), findsNothing);
  });

  testWidgets('a build without accounts has no Sign in', (tester) async {
    await register(cloudUrl: '');
    await open(
      tester,
      BlocProvider(
        create: (_) => PhoneSetupCubit(
          phoneHub: GetIt.I<PhoneHub>(),
          sessions: GetIt.I<HubSessions>(),
          pair: (_) async => throw UnimplementedError(),
        ),
        child: const WelcomeView(),
      ),
    );
    expect(find.byKey(const Key('welcome.start')), findsOneWidget);
    expect(find.byKey(const Key('welcome.restore')), findsNothing);
  });

  testWidgets('nothing to ask: no accounts in the build, or signed in', (
    tester,
  ) async {
    await register(cloudUrl: '');
    await open(tester, asker());
    await go(tester);
    expect(answers, [true]);
    await GetIt.I.reset();
    await register(state: AccountState(loaded: true, account: sam));
    await go(tester);
    expect(answers, [true]);
    expect(GetIt.I<LocalPrefs>().getBool(LocalPrefs.kSignInOffered), isNull);
  });

  testWidgets('signed in with no homes: setting up goes on', (tester) async {
    await register();
    await open(tester, asker());
    await go(tester);
    account.push(AccountState(loaded: true, account: sam));
    await frames(tester);
    expect(answers, [true]);
    expect(homes.calls, contains('homes'));
  });

  // §2a: "Get started" on a new phone, at home, and the hub doesn't know
  // this account.
  testWidgets('signed in with no homes, one is here: ask to join it', (
    tester,
  ) async {
    await register();
    var nearby = const [NearbyHub(id: 'h1', name: 'Lake house')];
    GetIt.I.registerFactory<AskHomeCubit>(
      () => AskHomeCubit(
        homes: homes,
        find: (_, {required wider}) async => nearby,
        pairedIds: () => const [],
        publicKey: () async => 'key',
        deviceName: () async => "Sam's Pixel",
        openInvite: (_, _) async => null,
        pair: (_) async => throw UnimplementedError(),
      ),
    );
    homes
      ..requests = const Ok(JoinRequests())
      ..asked = Ok(fixtureHomeRequests.outgoing.first);
    await open(tester, asker());
    await go(tester);
    account.push(AccountState(loaded: true, account: sam));
    await frames(tester);
    expect(answers, isEmpty, reason: 'it waits for the choice');
    await tester.tap(find.byKey(const Key('askHome.ask.h1')));
    await frames(tester);
    expect(find.text('Waiting for the owner'), findsOneWidget);
    // Their own hub after all: setting up goes on.
    await tester.tap(find.byKey(const Key('firstSignIn.continue')));
    await frames(tester);
    expect(answers, [true]);

    // Nothing here: it goes on by itself.
    nearby = const [];
    await GetIt.I<LocalPrefs>().setBool(
      LocalPrefs.kSignInOffered,
      value: false,
    );
    account.push(const AccountState(loaded: true));
    await go(tester);
    account.push(AccountState(loaded: true, account: sam));
    await frames(tester);
    expect(answers, [true], reason: 'still looking');
    await tester.pump(const Duration(seconds: 15));
    await frames(tester);
    expect(answers, [true, true]);
  });

  testWidgets('no answer from the cloud never holds setting up', (
    tester,
  ) async {
    await register();
    homes.homeList = const Err(AppFailure(FailureKind.offline));
    await open(tester, asker());
    await go(tester);
    account.push(AccountState(loaded: true, account: sam));
    await frames(tester);
    expect(answers, [true]);
  });

  testWidgets('signed in with a home: rejoin it, back as what they were', (
    tester,
  ) async {
    await register(role: HubRole.member);
    homes.homeList = Ok(fixtureHomes);
    await open(tester, asker());
    await go(tester);
    account.push(AccountState(loaded: true, account: sam));
    await frames(tester);
    expect(find.text(home.name), findsOneWidget);
    expect(answers, isEmpty, reason: 'it waits for the choice');
    await tester.tap(find.byKey(Key('homes.rejoin.${home.hubId}')));
    await frames(tester);
    expect(opened, [AppRoutes.cameras]);
    expect(find.text("You're back"), findsOneWidget);
    expect(answers, isNot(contains(true)), reason: 'no setting up after it');
    await tester.pump(const Duration(seconds: 10));
  });

  testWidgets('or goes on without it', (tester) async {
    await register();
    homes.homeList = Ok(fixtureHomes);
    await open(tester, asker());
    await go(tester);
    account.push(AccountState(loaded: true, account: sam));
    await frames(tester);
    await tester.tap(find.byKey(const Key('firstSignIn.continue')));
    await frames(tester);
    expect(answers, [true]);
  });

  testWidgets('after pairing it says why, and signing in goes on', (
    tester,
  ) async {
    await register();
    homes.homeList = Ok(fixtureHomes);
    await open(tester, asker(paired: true));
    await go(tester);
    expect(find.text('Optional. Gets you back on a new phone.'), findsOne);
    account.push(AccountState(loaded: true, account: sam));
    await frames(tester);
    expect(answers, [true]);
  });

  group('the hub just paired', () {
    Widget linker() => Builder(
      builder: (context) => Scaffold(
        body: TextButton(
          onPressed: () async {
            await offerHubLink(context);
            answers.add(true);
          },
          child: const Text('go'),
        ),
      ),
    );

    Future<void> pair(
      WidgetTester tester, {
      HubRole role = HubRole.owner,
      bool signedIn = true,
    }) async {
      await register(
        role: role,
        state: AccountState(loaded: true, account: signedIn ? sam : null),
      );
      await GetIt.I<HubSessions>().addPaired(paired(role: role), 't');
      await open(tester, linker());
    }

    testWidgets("nobody's yet: its owner is offered the link", (tester) async {
      await pair(tester);
      await go(tester);
      expect(find.text('Link this hub?'), findsOneWidget);
      expect(hub.accountState.linked, isFalse, reason: 'on the button only');
      await tester.tap(find.byKey(const Key('homes.hubLink.link')));
      await frames(tester);
      expect(hub.accountState.linked, isTrue);
      expect(answers, [true]);
    });

    testWidgets('linked already, a member, or signed out: no question', (
      tester,
    ) async {
      await pair(tester);
      hub.accountState = const AccountLink(linked: true, email: 'k***@x.com');
      await go(tester);
      expect(answers, [true]);
      await GetIt.I.reset();
      await pair(tester, role: HubRole.member);
      await go(tester);
      expect(answers, [true]);
      await GetIt.I.reset();
      await pair(tester, signedIn: false);
      await go(tester);
      expect(answers, [true]);
      expect(find.text('Link this hub?'), findsNothing);
    });
  });
}
