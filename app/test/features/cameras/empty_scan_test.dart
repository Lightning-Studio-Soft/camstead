import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/cameras/presentation/widgets/empty_scan.dart';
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

/// The first run on a phone (v1 review, findings 5 and 6): the empty
/// Cameras home scans in place, a found camera opens Add camera at its
/// password, and a camera added ends on Watch live.
void phoneSized(WidgetTester tester) {
  tester.view
    ..physicalSize = const Size(1170, 2532)
    ..devicePixelRatio = 3;
  addTearDown(tester.view.reset);
}

void main() {
  late AddCameraCubit cubit;
  late List<Object?> extras;
  late List<String> opened;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    cubit = AddCameraCubit(fakeHub());
    extras = [];
    opened = [];
  });
  tearDown(() async {
    await cubit.close();
    await GetIt.I.reset();
  });

  GoRouter router(Widget home) => GoRouter(
    routes: [
      GoRoute(
        path: '/',
        builder: (_, _) => Scaffold(body: home),
      ),
      GoRoute(
        path: '/add-camera',
        builder: (_, state) {
          extras.add(state.extra);
          opened.add(state.uri.toString());
          return BlocProvider.value(value: cubit, child: const AddCameraView());
        },
      ),
      GoRoute(
        path: '/cameras',
        builder: (_, state) {
          opened.add(state.uri.toString());
          return const Text('cameras');
        },
      ),
      GoRoute(
        path: '/camera/:id',
        builder: (_, state) {
          opened.add(state.uri.toString());
          return const Text('live');
        },
      ),
      GoRoute(
        path: AccountPaths.account,
        builder: (_, state) {
          opened.add(state.uri.toString());
          return const Text('account');
        },
      ),
      GoRoute(
        path: '/live-grid',
        builder: (_, state) {
          opened.add(state.uri.toString());
          return const Text('grid');
        },
      ),
    ],
  );

  testWidgets('the empty home lists what the scan found; a tap picks it', (
    tester,
  ) async {
    phoneSized(tester);
    final scan = AddCameraCubit(fakeHub());
    addTearDown(scan.close);
    await tester.pumpWidget(
      themedRouterApp(
        router(BlocProvider.value(value: scan, child: const EmptyScanView())),
      ),
    );
    await tester.pump();
    // Scanning: two placeholders, one line says so.
    expect(find.byKey(const Key('cameras.emptyScanning')), findsOneWidget);
    expect(find.text('Looking on your network'), findsOneWidget);

    await scan.discover();
    await tester.pumpAndSettle();
    expect(find.text('Found on your network'), findsOneWidget);
    final added = scan.state.devices.where((d) => d.added).map((d) => d.host);
    final free = scan.state.devices.where((d) => !d.added).toList();
    expect(free, isNotEmpty);
    for (final d in free) {
      expect(find.byKey(Key('cameras.found.${d.host}')), findsOneWidget);
    }
    for (final host in added) {
      expect(find.byKey(Key('cameras.found.$host')), findsNothing);
    }
    // "Other camera" stays for the rest.
    expect(find.byKey(const Key('cameras.emptyAdd')), findsOneWidget);

    await tester.tap(find.byKey(Key('cameras.found.${free.first.host}')));
    // Add camera's own scan never settles: fixed frames.
    for (var i = 0; i < 10; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    expect(opened, ['/add-camera']);
    final pick = extras.single! as AddCameraPick;
    expect(pick.device, free.first);
    expect(pick.found, scan.state.devices);
  });

  // Someone back on a new phone who tapped "Get started" first: the first
  // page and its "Sign in" don't come back, so it's here (ADR 0126).
  group('a way back home on this phone', () {
    late SeededAccount account;
    final button = find.byKey(const Key('cameras.emptySignIn'));

    Future<void> open(
      WidgetTester tester, {
      String cloudUrl = 'https://api.example',
      String hubId = 'phone-hub',
    }) async {
      phoneSized(tester);
      account = SeededAccount(const AccountState(loaded: true));
      GetIt.I
        ..unregister<PhoneHub>()
        ..registerSingleton<PhoneHub>(FakePhoneHub()..hubId = 'phone-hub')
        ..unregister<Env>()
        ..registerSingleton<Env>(
          Env(
            name: 'test',
            devMenu: true,
            demoLiveEvents: false,
            cloudUrl: cloudUrl,
          ),
        )
        ..registerSingleton<AccountCubit>(account);
      await GetIt.I<HubSessions>().addPaired(
        PairedHub(
          id: hubId,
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
      final scan = AddCameraCubit(fakeHub());
      addTearDown(scan.close);
      await tester.pumpWidget(
        themedRouterApp(
          router(BlocProvider.value(value: scan, child: const EmptyScanView())),
        ),
      );
      await scan.discover();
      await tester.pumpAndSettle();
    }

    testWidgets('Sign in opens the account, which lists the homes', (
      tester,
    ) async {
      await open(tester);
      expect(
        find.descendant(of: button, matching: find.text('Sign in')),
        findsOneWidget,
      );
      account.push(AccountState(loaded: true, account: sam));
      await tester.pumpAndSettle();
      expect(
        find.descendant(of: button, matching: find.text('Your homes')),
        findsOneWidget,
      );
      await tester.tap(button);
      await tester.pumpAndSettle();
      expect(opened, [AccountPaths.account]);
    });

    testWidgets('not on a hub of its own', (tester) async {
      await open(tester, hubId: 'hub-1');
      expect(find.byKey(const Key('cameras.emptyAdd')), findsOneWidget);
      expect(button, findsNothing);
    });

    testWidgets('not in a build without accounts', (tester) async {
      await open(tester, cloudUrl: '');
      expect(find.byKey(const Key('cameras.emptyAdd')), findsOneWidget);
      expect(button, findsNothing);
    });
  });

  // A pick from the empty home: Add camera starts at its password, and
  // Back returns to what was found, without scanning again.
  test('showFound, then pick: back goes to what was found', () async {
    final adder = AddCameraCubit(fakeHub());
    addTearDown(adder.close);
    const found = [
      DiscoveredDevice(
        host: '192.168.1.161',
        brand: 'reolink',
        name: 'Gate',
        added: false,
      ),
      DiscoveredDevice(
        host: '192.168.1.162',
        brand: 'reolink',
        name: 'Shed',
        added: false,
      ),
    ];
    adder.showFound(found);
    expect(adder.state.step, AddStep.choose);
    expect(adder.state.devices, found);
    await adder.pick(found.last);
    expect(adder.state.step, AddStep.credentials);
    expect(adder.state.host, '192.168.1.162');
    adder.back();
    expect(adder.state.step, AddStep.choose);
    expect(adder.state.devices, found);
  });

  testWidgets('a camera added ends on Watch live, Done is the quiet way out', (
    tester,
  ) async {
    phoneSized(tester);
    await cubit.discover();
    final r = router(const Text('home'));
    await tester.pumpWidget(themedRouterApp(r));
    await tester.pumpAndSettle();
    r.push('/add-camera').ignore();
    await tester.pumpAndSettle();
    cubit.manual('192.168.1.60');
    await cubit.submit(username: 'admin', password: 'pw');
    await tester.pumpAndSettle();
    expect(cubit.state.step, AddStep.done);
    expect(find.byKey(const Key('add.done')), findsOneWidget);
    await tester.ensureVisible(find.byKey(const Key('add.watch')));
    await tester.tap(find.byKey(const Key('add.watch')));
    await tester.pumpAndSettle();
    expect(opened.last, '/camera/${cubit.state.camera!.id}');
    expect(find.text('live'), findsOneWidget);
  });

  // Add camera as the only page (opened with `go`, as a link does): Done
  // has nothing to pop, so it goes to Cameras (v1 final pass, Mac).
  for (final pushed in [true, false]) {
    testWidgets(
      'Done ${pushed ? 'goes back' : 'goes to Cameras when nothing is under it'}',
      (tester) async {
        phoneSized(tester);
        await cubit.discover();
        final r = router(const Text('home'));
        await tester.pumpWidget(themedRouterApp(r));
        await tester.pumpAndSettle();
        if (pushed) {
          r.push('/add-camera').ignore();
        } else {
          r.go('/add-camera');
        }
        await tester.pumpAndSettle();
        cubit.manual('192.168.1.60');
        await cubit.submit(username: 'admin', password: 'pw');
        await tester.pumpAndSettle();
        await tester.ensureVisible(find.byKey(const Key('add.done')));
        await tester.tap(find.byKey(const Key('add.done')));
        await tester.pumpAndSettle();
        expect(find.byKey(const Key('add.done')), findsNothing);
        expect(find.text(pushed ? 'home' : 'cameras'), findsOneWidget);
        expect(opened.last, pushed ? '/add-camera' : '/cameras');
      },
    );
  }
}
