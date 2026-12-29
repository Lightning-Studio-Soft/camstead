import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/cameras/presentation/widgets/switch_home_sheet.dart';
import 'package:camstead/features/hub_setup/hub_setup_paths.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:camstead/features/pairing/presentation/widgets/add_home.dart';
import 'package:camstead/features/settings/presentation/screens/settings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';

PairedHub _paired(String id, {String name = 'Home'}) => PairedHub(
  id: id,
  name: name,
  addresses: const [],
  fingerprint: fakeB64,
  publicKey: fakeB64,
  deviceId: 'd1',
  role: HubRole.owner,
  pairedAt: testNow,
);

Future<void> frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

/// Pairs with the hub inside the app at once, or answers [failure].
class _Pairing implements PairingRepository {
  AppFailure? failure;

  @override
  Future<Result<PairedHub>> pair(PairLink link) async {
    if (failure case final failure?) return Err(failure);
    final hub = _paired('phone-hub');
    await GetIt.I<HubSessions>().addPaired(hub, 'token');
    return Ok(hub);
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

/// Another home on the same phone (ADR 0018 §5): a second hub, or cameras
/// this phone runs itself beside the hub it already has.
void main() {
  late FakePhoneHub phone;
  late HubSessions sessions;
  late _Pairing pairing;
  late ThemeCubit themes;
  late List<String> opened;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    final prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    // An iPhone: it can't be the home's hub, only run cameras itself.
    phone = FakePhoneHub(canBeHome: false);
    pairing = _Pairing();
    GetIt.I
      ..unregister<PhoneHub>()
      ..registerSingleton<PhoneHub>(phone)
      ..registerSingleton<PairingRepository>(pairing);
    sessions = GetIt.I<HubSessions>();
    themes = await themeCubit(prefs);
    opened = [];
  });
  tearDown(() async {
    await themes.close();
    await GetIt.I.reset();
  });

  Future<void> settings(WidgetTester tester) async {
    tester.view
      ..physicalSize = const Size(1170, 4200)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    GoRoute marker(String path) => GoRoute(
      path: path,
      builder: (context, state) {
        opened.add(state.uri.toString());
        return Scaffold(body: Text('at $path'));
      },
    );
    final router = GoRouter(
      routes: [
        GoRoute(path: '/', builder: (_, _) => const SettingsScreen()),
        marker(HubSetupPaths.root),
        marker(AppRoutes.pair),
        marker(AppRoutes.cameras),
        marker(Uri.parse(AppRoutes.addCameraFirstRun).path),
      ],
    );
    GetIt.I.registerSingleton<GoRouter>(router);
    await tester.pumpWidget(
      BlocProvider<ThemeCubit>.value(
        value: themes,
        child: themedRouterApp(router),
      ),
    );
    await frames(tester);
  }

  Future<void> tap(WidgetTester tester, String key) async {
    await tester.tap(find.byKey(Key(key)));
    await frames(tester);
  }

  String row(WidgetTester tester) =>
      tester.widget<CsRow>(find.byKey(const Key('settings.pair'))).title;

  for (final os in [AppOs.ios, AppOs.android]) {
    testWidgets('${os.name}: Phone only beside a hub, named first', (
      tester,
    ) async {
      addTearDown(PlatformCaps.debugOverride(PlatformCaps(os)));
      await sessions.addPaired(_paired('home-hub'), 'token');
      await settings(tester);
      expect(row(tester), 'Add another home');

      await tap(tester, 'settings.pair');
      expect(find.byType(AddHomeChoices), findsOneWidget);
      await tap(tester, 'addHome.phoneOnly');
      expect(find.text('Name this home'), findsOneWidget);
      expect(phone.calls, isEmpty, reason: 'nothing starts before a name');

      // Two homes called "Home" can't be told apart: a name first.
      CsButton add() =>
          tester.widget<CsButton>(find.byKey(const Key('addHome.add')));
      expect(add().onPressed, isNull);
      await tester.enterText(find.byKey(const Key('addHome.name')), '  Cabin ');
      await tester.pump();
      expect(add().onPressed, isNotNull);
      await tap(tester, 'addHome.add');

      expect(
        {for (final h in sessions.hubs) h.id: h.name},
        {'home-hub': 'Home', 'phone-hub': 'Cabin'},
      );
      expect(sessions.activeHub?.id, 'phone-hub');
      // Add a camera, over the new home's Cameras.
      expect(opened, contains(AppRoutes.addCameraFirstRun));
      expect(find.text('at /add-camera'), findsOneWidget);
      GetIt.I<GoRouter>().pop();
      await frames(tester);
      expect(find.text('at /cameras'), findsOneWidget);
    });
  }

  testWidgets('a hub is the other choice, and it opens Pair', (tester) async {
    await sessions.addPaired(_paired('home-hub'), 'token');
    await settings(tester);
    await tap(tester, 'settings.pair');
    await tap(tester, 'addHome.hub');
    expect(opened, [AppRoutes.pair]);
    expect(phone.calls, isEmpty);
  });

  testWidgets('a phone hub that fails says so; the first home stays', (
    tester,
  ) async {
    pairing.failure = const AppFailure(FailureKind.pairingCodeInvalid);
    await sessions.addPaired(_paired('home-hub'), 'token');
    await settings(tester);
    await tap(tester, 'settings.pair');
    await tap(tester, 'addHome.phoneOnly');
    await tester.enterText(find.byKey(const Key('addHome.name')), 'Cabin');
    await tester.pump();
    await tap(tester, 'addHome.add');
    expect(find.text("Couldn't start on this phone"), findsOneWidget);
    expect(find.byType(NameHomeForm), findsOneWidget, reason: 'try again');
    expect(sessions.activeHub?.id, 'home-hub');

    pairing.failure = null;
    await tap(tester, 'addHome.add');
    expect(sessions.activeHub?.name, 'Cabin');
    await tester.pump(const Duration(seconds: 8));
  });

  testWidgets('closing the sheets changes nothing', (tester) async {
    await sessions.addPaired(_paired('home-hub'), 'token');
    await settings(tester);
    await tap(tester, 'settings.pair');
    await tester.tapAt(const Offset(20, 20));
    await frames(tester);
    await tap(tester, 'settings.pair');
    await tap(tester, 'addHome.phoneOnly');
    await tester.tapAt(const Offset(20, 20));
    await frames(tester);
    expect(find.byType(NameHomeForm), findsNothing);
    expect(sessions.hubs.single.id, 'home-hub');
    expect(phone.calls, isEmpty);
    expect(opened, isEmpty);
  });

  testWidgets('Switch home: which one this phone runs, and one more', (
    tester,
  ) async {
    phone.hubId = 'phone-hub';
    await sessions.addPaired(_paired('home-hub'), 'token');
    await sessions.addPaired(_paired('phone-hub', name: 'Cabin'), 'token');
    var adds = 0;
    await tester.pumpWidget(
      themedApp(
        Scaffold(
          body: Builder(
            builder: (context) => TextButton(
              onPressed: () => showCsSheet<void>(
                context,
                builder: (_) => SwitchHomeBody(onAdd: () => adds++),
              ),
              child: const Text('open'),
            ),
          ),
        ),
      ),
    );
    await tester.tap(find.text('open'));
    await frames(tester);
    CsRow home(String id) => tester.widget<CsRow>(find.byKey(Key('hub.$id')));
    expect(home('phone-hub').subtitle, 'Phone only');
    expect(home('phone-hub').trailing, isNotNull, reason: 'showing now');
    expect(home('home-hub').subtitle, isNull);
    await tap(tester, 'hub.addHome');
    expect(adds, 1);
    await tap(tester, 'hub.home-hub');
    expect(sessions.activeHub?.id, 'home-hub');
    expect(find.byType(SwitchHomeBody), findsNothing);
  });

  // Where Phone only can't be added, the row goes straight to a hub.
  final straight = <(String, String, String, Future<void> Function())>[
    ('no home yet', 'Pair a hub', HubSetupPaths.root, () async {}),
    (
      'Phone only is the one home',
      'Pair a hub',
      HubSetupPaths.root,
      () async {
        phone.hubId = 'phone-hub';
        await sessions.addPaired(_paired('phone-hub'), 'token');
      },
    ),
    (
      'this phone runs one already, not showing',
      'Add another home',
      AppRoutes.pair,
      () async {
        phone.hubId = 'phone-hub';
        await sessions.addPaired(_paired('phone-hub'), 'token');
        await sessions.addPaired(_paired('home-hub'), 'token');
      },
    ),
    (
      'this phone runs one already, showing',
      'Add another home',
      AppRoutes.pair,
      () async {
        phone.hubId = 'phone-hub';
        await sessions.addPaired(_paired('home-hub'), 'token');
        await sessions.addPaired(_paired('phone-hub'), 'token');
      },
    ),
    (
      "a phone that can't run the hub",
      'Add another home',
      AppRoutes.pair,
      () async {
        phone.unsupported = true;
        await sessions.addPaired(_paired('home-hub'), 'token');
      },
    ),
    (
      'a computer',
      'Add another home',
      AppRoutes.pair,
      () async {
        addTearDown(
          PlatformCaps.debugOverride(const PlatformCaps(AppOs.macos)),
        );
        await sessions.addPaired(_paired('home-hub'), 'token');
      },
    ),
  ];
  for (final (name, title, to, arrange) in straight) {
    testWidgets('straight to a hub: $name', (tester) async {
      await arrange();
      await settings(tester);
      expect(row(tester), title);
      await tap(tester, 'settings.pair');
      expect(find.byType(AddHomeChoices), findsNothing);
      expect(opened, [to]);
    });
  }
}
