import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/hub_setup/domain/hub_setup_email.dart';
import 'package:camstead/features/hub_setup/hub_setup_paths.dart';
import 'package:camstead/features/hub_setup/presentation/cubit/hub_choice_cubit.dart';
import 'package:camstead/features/hub_setup/presentation/cubit/hub_setup_cubit.dart';
import 'package:camstead/features/hub_setup/presentation/screens/hub_setup_computer_screen.dart';
import 'package:camstead/features/hub_setup/presentation/screens/hub_setup_screen.dart';
import 'package:camstead/features/pairing/presentation/cubit/pairing_cubit.dart';
import 'package:camstead/features/pairing/presentation/cubit/phone_setup_cubit.dart';
import 'package:camstead/features/pairing/presentation/screens/pair_screen.dart';
import 'package:camstead/features/pairing/presentation/screens/welcome_screen.dart';
import 'package:camstead/features/pairing/presentation/widgets/scanner_view.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';
import '../pairing/pair_flow_fake.dart';
import 'hub_setup_fakes.dart';

/// "Use this phone" without a hub: Phone only's start, then done at once.
class _DonePhoneSetup extends PhoneSetupCubit {
  _DonePhoneSetup()
    : super(
        phoneHub: GetIt.I<PhoneHub>(),
        sessions: GetIt.I<HubSessions>(),
        pair: (_) async => throw UnimplementedError(),
      );

  int started = 0;

  @override
  Future<void> setUp({String? name}) async {
    started++;
    emit(const PhoneSetupState(status: PhoneSetupStatus.done));
  }
}

/// Pair, already connecting to a hub.
class _Connecting extends PairingCubit {
  _Connecting() : super(FakePairFlow()) {
    emit(const PairingState(stage: PairStage.connecting, hubName: 'Home'));
  }
}

/// Set up a hub (ADR 0103): Welcome's Hub setup, the ways to a hub, and On
/// a computer's Email me, Copy, Share and Pair hub.
void main() {
  final l = lookupAppLocalizations(const Locale('en'));

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    GetIt.I
      ..unregister<PhoneHub>()
      ..registerSingleton<PhoneHub>(FakePhoneHub());
  });
  tearDown(GetIt.I.reset);

  Future<void> frames(WidgetTester t, [int n = 8]) async {
    for (var i = 0; i < n; i++) {
      await t.pump(const Duration(milliseconds: 100));
    }
  }

  void phoneSized(WidgetTester tester) {
    tester.view
      ..physicalSize = const Size(1170, 2532)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
  }

  /// [home] at `/`, and every place it may go, each saying its path.
  GoRouter router(Widget home, List<String> opened) {
    GoRoute marker(String path) => GoRoute(
      path: path,
      builder: (context, state) {
        opened.add(state.uri.toString());
        return Scaffold(body: Text('at $path'));
      },
    );
    final r = GoRouter(
      routes: [
        GoRoute(path: '/', builder: (context, state) => home),
        marker(HubSetupPaths.root),
        marker(HubSetupPaths.computer),
        marker(AppRoutes.pair),
        marker(AppRoutes.cameras),
        marker(SettingsPaths.hub),
      ],
    );
    GetIt.I.registerSingleton<GoRouter>(r);
    return r;
  }

  testWidgets('Welcome: Get started opens Set up a hub without a phone hub', (
    tester,
  ) async {
    phoneSized(tester);
    // A phone that can't run the hub: Get started is Set up a hub.
    GetIt.I
      ..unregister<PhoneHub>()
      ..registerSingleton<PhoneHub>(FakePhoneHub(unsupported: true));
    final opened = <String>[];
    await tester.pumpWidget(
      themedRouterApp(
        router(
          BlocProvider(
            create: (_) => PhoneSetupCubit(
              phoneHub: GetIt.I<PhoneHub>(),
              sessions: GetIt.I<HubSessions>(),
              pair: (_) async => throw UnimplementedError(),
            ),
            child: const WelcomeView(),
          ),
          opened,
        ),
      ),
    );
    await frames(tester, 12);
    expect(find.text(l.pairingGetStarted), findsOneWidget);
    expect(find.text(l.commonPhoneCantRunHub), findsOneWidget);
    // One way to start: Hub setup isn't a second button.
    expect(find.text(l.pairingSetUpHub), findsNothing);
    await tester.ensureVisible(find.byKey(const Key('welcome.start')));
    await tester.tap(find.byKey(const Key('welcome.start')));
    await frames(tester);
    expect(opened, [HubSetupPaths.root]);
    // "I have a hub" pairs.
    GetIt.I<GoRouter>().pop();
    await frames(tester);
    await tester.ensureVisible(find.byKey(const Key('welcome.pair')));
    await tester.tap(find.byKey(const Key('welcome.pair')));
    await frames(tester);
    expect(opened, [HubSetupPaths.root, AppRoutes.pair]);
  });

  /// The guide over [setup], with [sharer] behind Send link.
  Widget guide({
    required bool thisPhone,
    bool onPhone = false,
    bool phoneOnly = false,
    bool fromPair = false,
    PhoneSetupCubit? setup,
    RecordingSharer? sharer,
  }) => MultiBlocProvider(
    providers: [
      BlocProvider<PhoneSetupCubit>(
        create: (_) =>
            setup ??
            PhoneSetupCubit(
              phoneHub: GetIt.I<PhoneHub>(),
              sessions: GetIt.I<HubSessions>(),
              pair: (_) async => throw UnimplementedError(),
            ),
      ),
      BlocProvider(create: (_) => HubChoiceCubit()),
    ],
    child: HubSetupView(
      thisPhone: thisPhone,
      onPhone: onPhone,
      phoneOnly: phoneOnly,
      fromPair: fromPair,
      sender: (message) => HubSetupCubit(
        mail: FakeHubSetupMail(),
        sharer: sharer ?? RecordingSharer(),
        message: message,
        accountEmail: () => null,
        openMail: (_) async => true,
        copy: (_) async {},
      ),
    ),
  );

  // The guide (2026-12-05): pick what stays home, Send link to its
  // section of the hub page, make it the hub, Scan code.
  group('Set up a hub', () {
    Future<List<String>> show(
      WidgetTester tester, {
      required bool thisPhone,
      bool onPhone = false,
      bool phoneOnly = false,
      PhoneSetupCubit? cubit,
      RecordingSharer? sharer,
    }) async {
      phoneSized(tester);
      final opened = <String>[];
      await tester.pumpWidget(
        themedRouterApp(
          router(
            guide(
              thisPhone: thisPhone,
              onPhone: onPhone,
              phoneOnly: phoneOnly,
              setup: cubit,
              sharer: sharer,
            ),
            opened,
          ),
        ),
      );
      await frames(tester);
      return opened;
    }

    Future<void> tap(WidgetTester tester, String key) async {
      await tester.ensureVisible(find.byKey(Key(key)));
      await tester.pump();
      await tester.tap(find.byKey(Key(key)));
      await frames(tester);
    }

    testWidgets('four steps; a computer to start with', (tester) async {
      await show(tester, thisPhone: true);
      expect(find.text(l.hubSetupTitle), findsOneWidget);
      expect(find.text(l.hubSetupIntro), findsOneWidget);
      for (final step in [
        l.hubSetupStepPick,
        l.hubSetupStepGet,
        l.hubSetupStepMake,
        l.hubSetupStepScan,
      ]) {
        expect(find.text(step), findsOneWidget, reason: step);
      }
      for (final k in ['thisPhone', 'computer', 'oldPhone', 'linux']) {
        expect(find.byKey(Key('hubSetup.$k')), findsOneWidget, reason: k);
      }
      expect(find.text(l.hubSetupGetComputer), findsOneWidget);
      expect(find.text(l.hubSetupMakeComputer), findsOneWidget);
      expect(find.text(l.hubSetupScanComputer), findsOneWidget);
      expect(find.text('mycamstead.com/hub#computer'), findsOneWidget);
      expect(find.byKey(const Key('hubSetup.moveNext')), findsNothing);
    });

    testWidgets('each pick has its own steps and section of the page', (
      tester,
    ) async {
      final sharer = RecordingSharer();
      await show(tester, thisPhone: true, sharer: sharer);

      await tap(tester, 'hubSetup.oldPhone');
      expect(find.text(l.hubSetupGetAndroid), findsOneWidget);
      expect(find.text(l.hubSetupMakeAndroid), findsOneWidget);
      expect(find.text(l.hubSetupScanAndroid), findsOneWidget);
      expect(find.text(l.hubSetupGetComputer), findsNothing);
      await tap(tester, 'hubSetup.share');
      expect(
        sharer.shared.single,
        l.hubSetupShareText('https://mycamstead.com/hub#android'),
      );

      await tap(tester, 'hubSetup.linux');
      expect(find.text(l.hubSetupGetPi), findsOneWidget);
      expect(find.text(l.hubSetupMakePi), findsOneWidget);
      expect(find.text('mycamstead.com/hub#linux'), findsOneWidget);
    });

    testWidgets('Phone only: what a hub adds; the cameras move after', (
      tester,
    ) async {
      await show(tester, thisPhone: true, onPhone: true, phoneOnly: true);
      expect(find.text(l.hubSetupIntroPhone), findsOneWidget);
      expect(find.text(l.hubSetupIntro), findsNothing);
      expect(find.text(l.hubSetupMoveNext), findsOneWidget);
    });

    testWidgets('Scan code goes to the pairing', (tester) async {
      final opened = await show(tester, thisPhone: true);
      expect(find.text(l.hubSetupScan), findsOneWidget);
      await tap(tester, 'hubSetup.pair');
      expect(opened, [AppRoutes.pair]);
    });

    testWidgets('an iPhone, or away from home: not this phone', (tester) async {
      await show(tester, thisPhone: false);
      expect(find.byKey(const Key('hubSetup.thisPhone')), findsNothing);
      expect(find.byKey(const Key('hubSetup.oldPhone')), findsOneWidget);
      expect(find.text(l.settingsHubOnlyOldPhoneHelper), findsOneWidget);
    });

    testWidgets('this phone, already Phone only: its Use as hub', (
      tester,
    ) async {
      final opened = await show(tester, thisPhone: true, onPhone: true);
      await tester.tap(find.byKey(const Key('hubSetup.thisPhone')));
      await frames(tester);
      expect(opened, [SettingsPaths.hub]);
    });

    testWidgets('this phone, no hub yet: starts it, then Settings → Hub', (
      tester,
    ) async {
      final cubit = _DonePhoneSetup();
      final opened = await show(tester, thisPhone: true, cubit: cubit);
      await tester.tap(find.byKey(const Key('hubSetup.thisPhone')));
      await frames(tester);
      expect(cubit.started, 1);
      // Settings → Hub over the cameras (pages build top first).
      expect(opened, unorderedEquals([AppRoutes.cameras, SettingsPaths.hub]));
      expect(find.text('at ${SettingsPaths.hub}'), findsOneWidget);
    });
  });

  test('each pick links its own section of the hub page', () {
    expect(HubChoice.values.map((c) => c.link.toString()), [
      'https://mycamstead.com/hub#computer',
      'https://mycamstead.com/hub#android',
      'https://mycamstead.com/hub#linux',
    ]);
    final cubit = HubChoiceCubit();
    expect(cubit.state, HubChoice.computer);
    cubit.pick(HubChoice.linux);
    expect(cubit.state, HubChoice.linux);
    unawaited(cubit.close());
  });

  group('On a computer', () {
    late FakeHubSetupMail mail;
    late RecordingSharer sharer;
    late List<Uri> drafts;

    Future<List<String>> show(WidgetTester tester, {String? account}) async {
      phoneSized(tester);
      mail = FakeHubSetupMail();
      sharer = RecordingSharer();
      drafts = [];
      final opened = <String>[];
      await tester.pumpWidget(
        themedRouterApp(
          router(
            BlocProvider(
              create: (_) => HubSetupCubit(
                mail: mail,
                sharer: sharer,
                message: testHubSetupMessage,
                accountEmail: () => account,
                openMail: (uri) async {
                  drafts.add(uri);
                  return true;
                },
                copy: (_) async {},
              ),
              child: const HubSetupComputerView(),
            ),
            opened,
          ),
        ),
      );
      await frames(tester);
      return opened;
    }

    testWidgets('the link as typed, three steps, and the buttons', (
      tester,
    ) async {
      await show(tester);
      expect(find.text('mycamstead.com/hub'), findsOneWidget);
      expect(find.text(l.hubSetupStepOpen), findsOneWidget);
      expect(find.text(l.hubSetupStepFollow), findsOneWidget);
      expect(find.text(l.hubSetupStepPair), findsOneWidget);
      for (final k in ['emailMe', 'copy', 'share', 'computerPair']) {
        expect(find.byKey(Key('hubSetup.$k')), findsOneWidget);
      }
    });

    testWidgets('signed in: it says where, and the cloud sends it', (
      tester,
    ) async {
      await show(tester, account: 'sam@example.com');
      expect(find.text(l.hubSetupEmailTo('sam@example.com')), findsOneWidget);
      await tester.tap(find.byKey(const Key('hubSetup.emailMe')));
      await frames(tester);
      expect(mail.calls, 1);
      expect(drafts, isEmpty);
      expect(find.text(l.hubSetupSent('s***@example.com')), findsOneWidget);
    });

    testWidgets('signed in, enough for today: says so', (tester) async {
      await show(tester, account: 'sam@example.com');
      mail.result = const Err(
        AppFailure(FailureKind.rateLimited, code: 'rate_limited'),
      );
      await tester.tap(find.byKey(const Key('hubSetup.emailMe')));
      await frames(tester);
      expect(find.text(l.hubSetupLimited), findsOneWidget);
    });

    testWidgets('signed out: a mail draft, no server', (tester) async {
      await show(tester);
      expect(find.text(l.hubSetupEmailDraft), findsOneWidget);
      await tester.tap(find.byKey(const Key('hubSetup.emailMe')));
      await frames(tester);
      expect(mail.calls, 0);
      expect(drafts.single.scheme, 'mailto');
    });

    testWidgets('Copy says so; Share opens the share sheet', (tester) async {
      await show(tester);
      await tester.tap(find.byKey(const Key('hubSetup.copy')));
      await frames(tester);
      expect(find.text(l.hubSetupCopied), findsOneWidget);
      await tester.tap(find.byKey(const Key('hubSetup.share')));
      await frames(tester);
      expect(sharer.subjects, [testHubSetupMessage.subject]);
    });

    testWidgets('the screen builds its message from the strings', (
      tester,
    ) async {
      phoneSized(tester);
      final seen = <HubSetupMessage>[];
      GetIt.I.registerFactoryParam<HubSetupCubit, HubSetupMessage, void>((
        message,
        _,
      ) {
        seen.add(message);
        return HubSetupCubit(
          mail: FakeHubSetupMail(),
          sharer: RecordingSharer(),
          message: message,
          accountEmail: () => null,
          openMail: (_) async => true,
          copy: (_) async {},
        );
      });
      await tester.pumpWidget(themedApp(const HubSetupComputerScreen()));
      await frames(tester);
      expect(tester.takeException(), isNull);
      expect(find.text('mycamstead.com/hub'), findsOneWidget);
      expect(seen.single.subject, l.hubSetupMailSubject);
      expect(seen.single.body, contains('https://mycamstead.com/hub'));
      expect(seen.single.link, Uri.parse('https://mycamstead.com/hub'));
    });

    testWidgets('Pair hub, once the hub runs', (tester) async {
      final opened = await show(tester);
      await tester.ensureVisible(
        find.byKey(const Key('hubSetup.computerPair')),
      );
      await tester.tap(find.byKey(const Key('hubSetup.computerPair')));
      await frames(tester);
      expect(opened, [AppRoutes.pair]);
    });
  });

  // The owner's "Pair your hub has no help on setting up a hub"
  // (2026-12-05): Pair's No hub yet? opens the guide, whose Scan code comes
  // back to that same Pair.
  group("From Pair's No hub yet?", () {
    late GoRouter r;

    Future<void> show(WidgetTester tester, {PairingCubit? pairing}) async {
      phoneSized(tester);
      if (!GetIt.I.isRegistered<ScannerBuilder>()) {
        GetIt.I.registerSingleton<ScannerBuilder>(
          (context, onCode) => const ScannerUnavailable(),
        );
      }
      r = GoRouter(
        initialLocation: AppRoutes.pair,
        routes: [
          GoRoute(
            path: AppRoutes.pair,
            builder: (context, state) => BlocProvider(
              create: (_) => pairing ?? PairingCubit(FakePairFlow()),
              child: const PairView(),
            ),
          ),
          GoRoute(
            path: HubSetupPaths.root,
            builder: (context, state) => guide(
              thisPhone: true,
              fromPair: HubSetupPaths.isFromPair(state.uri),
            ),
          ),
        ],
      );
      await tester.pumpWidget(themedRouterApp(r));
      await frames(tester);
    }

    Future<void> tap(WidgetTester tester, String key) async {
      await tester.ensureVisible(find.byKey(Key(key)));
      await tester.pump();
      await tester.tap(find.byKey(Key(key)));
      await frames(tester);
    }

    testWidgets('opens the guide; Scan code comes back to that Pair', (
      tester,
    ) async {
      await show(tester);
      expect(find.text(l.pairingNoHub), findsOneWidget);
      await tap(tester, 'pair.noHub');
      expect(find.text(l.hubSetupTitle), findsOneWidget);
      expect(r.canPop(), isTrue);

      await tap(tester, 'hubSetup.pair');
      expect(find.byType(PairView), findsOneWidget);
      expect(find.byType(HubSetupView), findsNothing);
      expect(r.canPop(), isFalse, reason: 'the same Pair, not a second');
    });

    testWidgets('only while idle: not once it is connecting', (tester) async {
      await show(tester, pairing: _Connecting());
      expect(find.byKey(const Key('pair.noHub')), findsNothing);
    });
  });

  // Every "Pair hub" with no hub at home yet opens the guide first.
  testWidgets('Pair hub: the guide without a hub, Pair with one', (
    tester,
  ) async {
    final sessions = GetIt.I<HubSessions>();
    expect(HubSetupPaths.pairOrGuide(sessions), HubSetupPaths.root);
    await sessions.addPaired(
      PairedHub(
        id: 'home-hub',
        name: 'Home',
        addresses: const [],
        fingerprint: fakeB64,
        publicKey: fakeB64,
        deviceId: 'd1',
        role: HubRole.owner,
        pairedAt: testNow,
      ),
      'token',
    );
    expect(HubSetupPaths.pairOrGuide(sessions), AppRoutes.pair);
  });
}
