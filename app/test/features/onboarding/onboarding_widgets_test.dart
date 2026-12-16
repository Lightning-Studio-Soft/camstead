import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/alerts/alerts_paths.dart';
import 'package:camstead/features/cameras/presentation/widgets/home_status.dart';
import 'package:camstead/features/cameras/presentation/widgets/mode_switch.dart';
import 'package:camstead/features/onboarding/domain/setup_guide.dart';
import 'package:camstead/features/onboarding/presentation/cubit/alerts_setup_cubit.dart';
import 'package:camstead/features/onboarding/presentation/cubit/setup_guide_cubit.dart';
import 'package:camstead/features/onboarding/presentation/widgets/os_prompts.dart';
import 'package:camstead/features/onboarding/presentation/widgets/setup_guide_card.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';
import 'setup_guide_cubit_test.dart' show RealHome, hubInfo;

/// A hub at home whose owner hasn't chosen Away from home: no cloud.
class _NoCloud extends RealHome {
  int tests = 0;
  @override
  Future<Result<HubInfo>> hub() async => Ok(hubInfo());
  @override
  Future<Result<int>> sendTestAlert() async {
    tests++;
    return const Ok(0);
  }
}

void main() {
  late List<Camera> cameras;
  late LocalPrefs prefs;
  late FakeAlertPermission permission;

  setUpAll(() async {
    cameras = (await fakeHub().cameras()).valueOrNull!;
  });

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    permission = FakeAlertPermission();
    GetIt.I
      ..registerSingleton<LocalPrefs>(prefs)
      ..registerSingleton<AlertPermission>(permission)
      ..registerFactoryParam<AlertsSetupCubit, HubRepository, void>(
        (hub, _) => AlertsSetupCubit(hub: hub, permission: permission),
      );
  });
  tearDown(GetIt.I.reset);

  group('SetupGuideCard', () {
    Future<SetupGuideCubit> pump(WidgetTester tester) async {
      final cubit = SetupGuideCubit(
        hub: RealHome(),
        prefs: prefs,
        permission: permission,
        setup: GuideSetup.owner,
        clock: testClock,
        pairedAt: testNow,
        hubKept: () => false,
      );
      addTearDown(cubit.close);
      await tester.runAsync(cubit.start);
      cubit.sync(cameras: 1, mode: HubMode.home, hub: hubInfo());
      await tester.pumpWidget(
        themedApp(
          Scaffold(
            body: BlocProvider.value(
              value: cubit,
              child: const SetupGuideCard(manages: true),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      return cubit;
    }

    testWidgets('shows three steps with the first ticked', (tester) async {
      await pump(tester);
      expect(find.byKey(const Key('guide.card')), findsOneWidget);
      expect(find.text('1 of 3 done'), findsOneWidget);
      for (final s in ['camera', 'alerts', 'away']) {
        expect(find.byKey(Key('guide.step.$s')), findsOneWidget);
      }
      // Ticked from the real state; tapping it opens its place.
      final camera = tester.getSemantics(
        find.byKey(const Key('guide.step.camera')),
      );
      expect(camera, isNotNull);
    });

    testWidgets('Turn on alerts explains before the phone asks', (
      tester,
    ) async {
      await pump(tester);
      await tester.tap(find.byKey(const Key('guide.step.alerts')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('alerts.explain')), findsOneWidget);
      expect(find.text('Know when someone comes'), findsOneWidget);
      expect(permission.asked, 0, reason: 'nothing asked before Turn on');
      await tester.tap(find.byKey(const Key('alerts.turnOn')));
      await tester.pumpAndSettle();
      expect(permission.asked, 1);
      expect(find.byKey(const Key('alerts.on')), findsOneWidget);
    });

    testWidgets('no cloud: One more step, and Turn on opens Away from home', (
      tester,
    ) async {
      GetIt.I.unregister<AlertsSetupCubit>();
      GetIt.I.registerFactoryParam<AlertsSetupCubit, HubRepository, void>(
        (hub, _) => AlertsSetupCubit(
          hub: hub,
          permission: permission,
          checksCloud: true,
        ),
      );
      final hub = _NoCloud();
      final cubit = SetupGuideCubit(
        hub: hub,
        prefs: prefs,
        permission: permission,
        setup: GuideSetup.owner,
        clock: testClock,
        pairedAt: testNow,
        hubKept: () => false,
      );
      addTearDown(cubit.close);
      await tester.runAsync(cubit.start);
      cubit.sync(cameras: 1, mode: HubMode.home, hub: hubInfo());
      final router = GoRouter(
        routes: [
          GoRoute(
            path: '/',
            builder: (_, _) => Scaffold(
              body: BlocProvider.value(
                value: cubit,
                child: const SetupGuideCard(manages: true),
              ),
            ),
          ),
          GoRoute(
            path: AppRoutes.awaySetup,
            builder: (_, _) => const Scaffold(body: Text('away setup')),
          ),
        ],
      );
      addTearDown(router.dispose);
      await tester.pumpWidget(themedRouterApp(router));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('guide.step.alerts')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('alerts.turnOn')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('alerts.noCloud')), findsOneWidget);
      expect(find.text('One more step'), findsOneWidget);
      expect(find.byKey(const Key('alerts.sendTest')), findsNothing);
      expect(hub.tests, 0, reason: 'no test alert without a cloud');
      await tester.tap(find.byKey(const Key('alerts.turnOnCloud')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('alerts.sheet')), findsNothing);
      expect(find.text('away setup'), findsOneWidget);
    });

    // The owner's "Setup guide just takes me to home page" (2026-12-14).
    testWidgets('Settings opens it with every step done, and brings it back '
        'into view', (tester) async {
      permission.access = AlertAccess.on;
      final cubit = SetupGuideCubit(
        hub: RealHome(),
        prefs: prefs,
        permission: permission,
        setup: GuideSetup.owner,
        clock: testClock,
        pairedAt: testNow,
        hubKept: () => false,
      );
      addTearDown(cubit.close);
      await tester.runAsync(cubit.start);
      cubit.sync(
        cameras: 1,
        mode: HubMode.away,
        hub: hubInfo(helper: 'https://h'),
      );
      final list = ScrollController();
      addTearDown(list.dispose);
      Widget page(String name) => Scaffold(body: Text(name));
      final router = GoRouter(
        routes: [
          GoRoute(
            path: '/',
            builder: (_, _) => Scaffold(
              body: CustomScrollView(
                controller: list,
                slivers: [
                  const SliverToBoxAdapter(child: SizedBox(height: 200)),
                  SliverToBoxAdapter(
                    child: BlocProvider.value(
                      value: cubit,
                      child: const SetupGuideCard(manages: true),
                    ),
                  ),
                  const SliverToBoxAdapter(child: SizedBox(height: 4000)),
                ],
              ),
            ),
          ),
          GoRoute(
            path: AppRoutes.addCamera,
            builder: (_, _) => page('add camera'),
          ),
          GoRoute(path: AlertsPaths.alerts, builder: (_, _) => page('alerts')),
          GoRoute(
            path: AppRoutes.awaySetup,
            builder: (_, _) => page('away setup'),
          ),
        ],
      );
      addTearDown(router.dispose);
      await tester.pumpWidget(themedRouterApp(router));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('guide.card')), findsNothing);
      list.jumpTo(2000);
      await tester.pump();

      await tester.runAsync(
        () => SetupGuideCubit.reopen(prefs, cubit.hub.hubId),
      );
      await tester.pumpAndSettle();
      expect(find.text('3 of 3 done'), findsOneWidget);
      expect(find.byKey(const Key('guide.card')).hitTestable(), findsOneWidget);

      for (final (step, place) in [
        ('camera', 'add camera'),
        ('alerts', 'alerts'),
        ('away', 'away setup'),
      ]) {
        await tester.tap(find.byKey(Key('guide.step.$step')));
        await tester.pumpAndSettle();
        expect(find.text(place), findsOneWidget);
        router.pop();
        await tester.pumpAndSettle();
      }

      await tester.tap(find.byKey(const Key('guide.close')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('guide.card')), findsNothing);
    });

    testWidgets('Hide for now takes the card away', (tester) async {
      await pump(tester);
      await tester.tap(find.byKey(const Key('guide.menu')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('guide.hide')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('guide.card')), findsNothing);
    });
  });

  group('HomeStatusLine', () {
    Future<int> pump(WidgetTester tester, HomeStatus status) async {
      var turnOn = 0;
      await tester.pumpWidget(
        themedApp(
          Scaffold(
            body: HomeStatusLine(
              status: status,
              onOpen: () {},
              onTurnOn: () => turnOn++,
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      if (find
          .byKey(const Key('cameras.status.turnOn'))
          .evaluate()
          .isNotEmpty) {
        await tester.tap(find.byKey(const Key('cameras.status.turnOn')));
      }
      return turnOn;
    }

    testWidgets('alerts off at Home: says so and offers Turn on', (
      tester,
    ) async {
      final online = [
        for (final c in cameras)
          if (c.status != CameraStatus.offline) c,
      ];
      final status = HomeStatus(
        cameras: online,
        mode: HubMode.home,
        controls: true,
        access: AlertAccess.on,
        awayReady: true,
      );
      expect(status.kind, HomeStatusKind.alertsOff);
      expect(await pump(tester, status), 1);
    });

    testWidgets('Away and allowed: watching, no button', (tester) async {
      final online = [
        for (final c in cameras)
          if (c.status != CameraStatus.offline) c,
      ];
      final status = HomeStatus(
        cameras: online,
        mode: HubMode.away,
        controls: true,
        access: AlertAccess.on,
        awayReady: true,
      );
      expect(status.kind, HomeStatusKind.watching);
      expect(await pump(tester, status), 0);
      expect(find.textContaining('watching'), findsOneWidget);
    });

    test('a camera offline is said first; a refused phone says so', () {
      final down = HomeStatus(
        cameras: [cameras.first.copyWith(status: CameraStatus.offline)],
        mode: HubMode.away,
        controls: true,
        access: AlertAccess.on,
        awayReady: null,
      );
      expect(down.kind, HomeStatusKind.offline);
      final refused = HomeStatus(
        cameras: [cameras.first.copyWith(status: CameraStatus.online)],
        mode: HubMode.away,
        controls: true,
        access: AlertAccess.off,
        awayReady: null,
      );
      expect(refused.kind, HomeStatusKind.deviceOff);
      // Even at Home: the phone's own setting is what needs fixing.
      expect(
        HomeStatus(
          cameras: [cameras.first.copyWith(status: CameraStatus.online)],
          mode: HubMode.home,
          controls: true,
          access: AlertAccess.off,
          awayReady: null,
        ).kind,
        HomeStatusKind.deviceOff,
      );
    });

    // The v1 final pass (Mac): the line said "Alerts off" for the
    // computer's notifications right above the Home card's "Alerts off"
    // for the home's mode. The device's setting is named for what it is.
    for (final desktop in [false, true]) {
      testWidgets(
        'notifications refused on this ${desktop ? 'computer' : 'phone'}: '
        'named so, Turn on',
        (tester) async {
          if (desktop) {
            addTearDown(
              PlatformCaps.debugOverride(const PlatformCaps(AppOs.macos)),
            );
          }
          final status = HomeStatus(
            cameras: [cameras.first.copyWith(status: CameraStatus.online)],
            mode: HubMode.away,
            controls: true,
            access: AlertAccess.off,
            awayReady: true,
          );
          expect(await pump(tester, status), 1);
          final words = desktop
              ? 'Notifications off on this computer'
              : 'Notifications off on this phone';
          expect(find.text(words), findsOneWidget);
          expect(find.textContaining('Alerts off'), findsNothing);
        },
      );
    }
  });

  testWidgets('Home and Away are two cards; tapping Away picks it', (
    tester,
  ) async {
    HubMode? picked;
    await tester.pumpWidget(
      themedApp(
        Scaffold(
          body: ModeSwitch(
            mode: HubMode.home,
            onChanged: (m) => picked = m,
            homeLabel: "I'm home",
            awayLabel: "I'm away",
            homeHelper: 'Alerts off',
            awayHelper: 'Alerts on',
          ),
        ),
      ),
    );
    expect(find.byKey(const Key('mode.home')), findsOneWidget);
    await tester.tap(find.byKey(const Key('mode.away')));
    await tester.pumpAndSettle();
    expect(picked, HubMode.away);
  });

  testWidgets('the demo banner offers Set up', (tester) async {
    var setUp = 0;
    await tester.pumpWidget(
      themedApp(Scaffold(body: DemoBanner(onSetUp: () => setUp++))),
    );
    await tester.tap(find.byKey(const Key('cameras.demo.setUp')));
    expect(setUp, 1);
  });

  group('CsEmptyState', () {
    testWidgets('an empty moment is warm, with one primary button', (
      tester,
    ) async {
      await tester.pumpWidget(
        themedApp(
          Scaffold(
            body: CsEmptyState.empty(
              title: 'All quiet so far',
              actionLabel: 'Watch live',
              onAction: () {},
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      final button = tester.widget<CsButton>(find.byType(CsButton));
      expect(button.variant, CsButtonVariant.primary);
    });

    testWidgets('a problem stays plain, with a secondary button', (
      tester,
    ) async {
      await tester.pumpWidget(
        themedApp(
          Scaffold(
            body: CsEmptyState(
              title: 'Not supported',
              actionLabel: 'Retry',
              onAction: () {},
            ),
          ),
        ),
      );
      final button = tester.widget<CsButton>(find.byType(CsButton));
      expect(button.variant, CsButtonVariant.secondary);
    });
  });

  group('OS prompts', () {
    test('Windows explains the firewall until it is allowed', () async {
      const windows = PlatformCaps(AppOs.windows);
      expect(osPromptAhead(caps: windows, prefs: prefs), OsPrompt.firewall);
      await prefs.setBool(LocalPrefs.kHubFirewall, value: true);
      expect(osPromptAhead(caps: windows, prefs: prefs), isNull);
    });

    testWidgets(
      'the firewall sheet says Camstead asks, Private networks only',
      (tester) async {
        await tester.pumpWidget(
          themedApp(
            const Scaffold(
              body: SingleChildScrollView(
                child: OsPromptSheet(prompt: OsPrompt.firewall),
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        // The runner elevates camstead.exe itself (firewall_rules.h), so the
        // prompt names Camstead, and its rules are Private-profile only.
        expect(find.text('Windows asks to allow Camstead'), findsOneWidget);
        expect(find.byKey(const Key('osPrompt.private')), findsOneWidget);
        expect(find.text('Only on a Private network'), findsOneWidget);

        await tester.pumpWidget(
          themedApp(
            const Scaffold(
              body: SingleChildScrollView(
                child: OsPromptSheet(prompt: OsPrompt.localNetwork),
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('osPrompt.private')), findsNothing);
      },
    );

    test('macOS explains Local Network once; phones have none', () async {
      const mac = PlatformCaps(AppOs.macos);
      expect(osPromptAhead(caps: mac, prefs: prefs), OsPrompt.localNetwork);
      await prefs.setBool(kLocalNetworkExplained, value: true);
      expect(osPromptAhead(caps: mac, prefs: prefs), isNull);
      const android = PlatformCaps(AppOs.android);
      expect(osPromptAhead(caps: android, prefs: prefs), isNull);
    });

    testWidgets('"Local network is off": System Settings\' own words', (
      tester,
    ) async {
      final opened = <Uri>[];
      final real = Links.externalOpener;
      Links.externalOpener = (uri) async {
        opened.add(uri);
        return true;
      };
      addTearDown(() => Links.externalOpener = real);
      await tester.pumpWidget(
        themedApp(
          const Scaffold(
            body: SingleChildScrollView(child: LocalNetworkOffSheet()),
          ),
        ),
      );
      await tester.pumpAndSettle();
      // macOS 26's own words: System Settings → Privacy & Security →
      // Local Network (the Mac, v1 final QA).
      expect(find.text('Open System Settings'), findsOneWidget);
      expect(find.text('Privacy & Security'), findsOneWidget);
      expect(find.text('Local Network: turn on Camstead'), findsOneWidget);
      await tester.tap(find.byKey(const Key('localNetwork.open')));
      await tester.pump();
      expect(opened, hasLength(1));
      expect(opened.single.scheme, 'x-apple.systempreferences');
      expect(opened.single.path, 'com.apple.preference.security');
    });
  });
}
