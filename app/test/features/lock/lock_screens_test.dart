import 'dart:async';

import 'package:camstead/core/router/navigator_keys.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/builtin_palettes.dart';
import 'package:camstead/core/theme/theme_engine.dart';
import 'package:camstead/features/lock/data/biometrics.dart';
import 'package:camstead/features/lock/domain/lock_settings.dart';
import 'package:camstead/features/lock/lock_routes.dart';
import 'package:camstead/features/lock/presentation/cubit/app_lock_cubit.dart';
import 'package:camstead/features/lock/presentation/screens/app_lock_screen.dart';
import 'package:camstead/features/lock/presentation/widgets/app_lock_gate.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/foundation.dart';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';

import '../../helpers/test_app.dart';
import 'lock_fakes.dart';

/// The app under the lock: a counter, so taps that get through show.
class _Home extends StatefulWidget {
  const _Home();

  @override
  State<_Home> createState() => _HomeState();
}

class _HomeState extends State<_Home> {
  int taps = 0;

  @override
  Widget build(BuildContext context) => Scaffold(
    body: Center(
      child: TextButton(
        key: const Key('home.button'),
        onPressed: () => setState(() => taps++),
        child: Text('Cameras $taps'),
      ),
    ),
  );
}

Widget _app(AppLockCubit lock, {Widget home = const _Home()}) => MaterialApp(
  debugShowCheckedModeBanner: false,
  theme: ThemeEngine.build(BuiltinPalettes.lagoon, const Appearance()),
  localizationsDelegates: AppLocalizations.localizationsDelegates,
  supportedLocales: AppLocalizations.supportedLocales,
  builder: (context, child) => AppLockGate(cubit: lock, child: child!),
  home: home,
);

Widget _routerApp(AppLockCubit lock, GoRouter router) => MaterialApp.router(
  debugShowCheckedModeBanner: false,
  theme: ThemeEngine.build(BuiltinPalettes.lagoon, const Appearance()),
  localizationsDelegates: AppLocalizations.localizationsDelegates,
  supportedLocales: AppLocalizations.supportedLocales,
  routerConfig: router,
  builder: (context, child) => AppLockGate(cubit: lock, child: child!),
);

void _phone(WidgetTester tester) {
  tester.view
    ..physicalSize = const Size(1170, 2532)
    ..devicePixelRatio = 3;
  addTearDown(tester.view.reset);
}

Future<void> _frames(WidgetTester tester, [int n = 6]) async {
  for (var i = 0; i < n; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

Future<void> _type(WidgetTester tester, String digits) async {
  for (final d in digits.split('')) {
    await tester.tap(find.byKey(Key('lock.key.$d')));
    await tester.pump();
  }
  await _frames(tester);
}

/// Drags through the pattern's dots ("0"…"8", row by row).
Future<void> _draw(WidgetTester tester, String dots) async {
  final pad = tester.getRect(find.byKey(const Key('lock.pattern')));
  final cell = pad.width / 3;
  Offset at(String d) {
    final i = int.parse(d);
    return pad.topLeft + Offset((i % 3 + 0.5) * cell, (i ~/ 3 + 0.5) * cell);
  }

  final g = await tester.startGesture(at(dots[0]));
  for (final d in dots.split('').skip(1)) {
    await g.moveTo(at(d));
    await tester.pump(const Duration(milliseconds: 16));
  }
  await g.up();
  await _frames(tester);
}

bool _locked(WidgetTester tester) =>
    find.byKey(const Key('lock.screen')).evaluate().isNotEmpty;

void main() {
  late LockRig rig;
  setUp(() async => rig = await LockRig.create());

  group('Lock screen', () {
    testWidgets('covers the app on a cold start; taps never reach it', (
      tester,
    ) async {
      _phone(tester);
      final lock = await rig.locked();
      await tester.pumpWidget(_app(lock));
      await _frames(tester);
      expect(_locked(tester), isTrue);
      expect(find.text('Enter your PIN'), findsOneWidget);
      await tester.tap(
        find.byKey(const Key('home.button')),
        warnIfMissed: false,
      );
      await tester.pump();
      expect(find.text('Cameras 0'), findsOneWidget);
      expect(find.byKey(const Key('lock.biometrics')), findsNothing);
      await lock.close();
    });

    testWidgets('a wrong PIN shakes and says so; the right one unlocks', (
      tester,
    ) async {
      _phone(tester);
      final lock = await rig.locked();
      await tester.pumpWidget(_app(lock));
      await _frames(tester);

      await _type(tester, '9999');
      expect(_locked(tester), isTrue);
      expect(find.text('Wrong PIN'), findsOneWidget);

      await _type(tester, '1');
      expect(find.text('Wrong PIN'), findsNothing, reason: 'typing clears it');
      await _type(tester, '234');
      await _frames(tester);
      expect(_locked(tester), isFalse);
      await tester.tap(find.byKey(const Key('home.button')));
      await tester.pump();
      expect(find.text('Cameras 1'), findsOneWidget);
      await lock.close();
    });

    testWidgets('after five wrong PINs it counts down, then lets you try', (
      tester,
    ) async {
      _phone(tester);
      final lock = await rig.locked();
      await tester.pumpWidget(_app(lock));
      await _frames(tester);
      for (var i = 0; i < 5; i++) {
        await _type(tester, '0000');
      }
      expect(find.text('Try again in 0:30'), findsOneWidget);
      await _type(tester, '1234');
      expect(_locked(tester), isTrue, reason: 'the pad is off while waiting');

      rig.clock.advance(const Duration(seconds: 10));
      await tester.pump(const Duration(seconds: 1));
      expect(find.text('Try again in 0:20'), findsOneWidget);
      rig.clock.advance(const Duration(seconds: 20));
      await tester.pump(const Duration(seconds: 1));
      await _frames(tester, 3); // the old line fades out
      expect(find.textContaining('Try again'), findsNothing);
      await _type(tester, '1234');
      expect(_locked(tester), isFalse);
      await lock.close();
    });

    testWidgets('biometrics: asked as it shows, and it unlocks', (
      tester,
    ) async {
      _phone(tester);
      final lock = await rig.locked(biometrics: true);
      rig.biometricsOnce(BiometricResult.success);
      await tester.pumpWidget(_app(lock));
      await _frames(tester, 10);
      expect(rig.biometrics.reasons, ['Unlock Camstead']);
      expect(_locked(tester), isFalse);
      await lock.close();
    });

    testWidgets('biometrics: a failure stays on the pad; the key retries', (
      tester,
    ) async {
      _phone(tester);
      final lock = await rig.locked(biometrics: true);
      rig.biometricsOnce(BiometricResult.failed);
      await tester.pumpWidget(_app(lock));
      await _frames(tester);
      expect(rig.biometrics.prompts, 1);
      expect(_locked(tester), isTrue);
      expect(find.byKey(const Key('lock.biometrics')), findsOneWidget);

      rig.biometricsOnce(BiometricResult.success);
      await tester.tap(find.byKey(const Key('lock.biometrics')));
      await _frames(tester);
      expect(rig.biometrics.prompts, 2);
      expect(_locked(tester), isFalse);
      await lock.close();
    });

    testWidgets('a pattern: wrong, then right', (tester) async {
      _phone(tester);
      final lock = await rig.locked(method: LockMethod.pattern);
      await tester.pumpWidget(_app(lock));
      await _frames(tester);
      expect(find.text('Draw your pattern'), findsOneWidget);
      await _draw(tester, '0367');
      expect(find.text('Wrong pattern'), findsOneWidget);
      expect(_locked(tester), isTrue);
      // 0 → 2 passes over 1, which joins: 0-(1)-2-5-8.
      await _draw(tester, '0258');
      expect(_locked(tester), isFalse);
      await lock.close();
    });

    testWidgets('Forgot it? removes the hubs after a confirm', (tester) async {
      _phone(tester);
      final lock = await rig.locked();
      await tester.pumpWidget(_app(lock));
      await _frames(tester);
      await tester.tap(find.byKey(const Key('lock.forgot')));
      await _frames(tester);
      expect(find.text('Start over?'), findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await _frames(tester);
      expect(rig.forgotten, 0);

      await tester.tap(find.byKey(const Key('lock.forgot')));
      await _frames(tester);
      await tester.tap(find.byKey(const Key('lock.forgotConfirm')));
      await _frames(tester);
      expect(rig.forgotten, 1);
      expect(_locked(tester), isFalse);
      expect(lock.state.enabled, isFalse);
      await lock.close();
    });

    testWidgets('the back button never reaches the routes under it', (
      tester,
    ) async {
      _phone(tester);
      final lock = await rig.locked();
      final router = GoRouter(
        initialLocation: '/b',
        routes: [
          GoRoute(
            path: '/',
            builder: (_, _) => const Scaffold(body: Text('Page A')),
            routes: [
              GoRoute(
                path: 'b',
                builder: (_, _) => const Scaffold(body: Text('Page B')),
              ),
            ],
          ),
        ],
      );
      addTearDown(router.dispose);
      await tester.pumpWidget(_routerApp(lock, router));
      await _frames(tester);
      expect(await tester.binding.handlePopRoute(), isTrue);
      await _frames(tester);
      await _type(tester, '1234');
      expect(find.text('Page B'), findsOneWidget);

      // Unlocked, back works again.
      await tester.binding.handlePopRoute();
      await _frames(tester);
      expect(find.text('Page A'), findsOneWidget);
      await lock.close();
    });

    testWidgets('Android sends back to Flutter while locked, and the app '
        'gets its own answer back after (else Android closes the app)', (
      tester,
    ) async {
      _phone(tester);
      // WidgetsApp tells Android nothing before the app has a lifecycle.
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      final told = <bool>[];
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async {
          if (call.method == 'SystemNavigator.setFrameworkHandlesBack') {
            told.add(call.arguments as bool);
          }
          return null;
        },
      );
      addTearDown(
        () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          SystemChannels.platform,
          null,
        ),
      );
      final lock = await rig.locked();
      final router = GoRouter(
        routes: [
          GoRoute(
            path: '/',
            builder: (_, _) => const Scaffold(body: Text('Page A')),
            routes: [
              GoRoute(
                path: 'b',
                builder: (_, _) => const Scaffold(body: Text('Page B')),
              ),
            ],
          ),
        ],
      );
      addTearDown(router.dispose);
      await tester.pumpWidget(_routerApp(lock, router));
      await _frames(tester);
      expect(told.last, isTrue, reason: 'locked on a root page');

      await _type(tester, '1234');
      expect(told.last, isFalse, reason: "the root page can't pop");

      unawaited(router.push('/b'));
      await _frames(tester);
      expect(told.last, isTrue);
      await lock.setLockAfter(LockAfter.immediately);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await _frames(tester);
      expect(_locked(tester), isTrue);
      router.pop();
      await _frames(tester);
      expect(told.last, isTrue, reason: 'locked, even over a root page');
      await _type(tester, '1234');
      expect(told.last, isFalse);
      await lock.close();
    });

    testWidgets('locks again on return after the chosen time', (tester) async {
      _phone(tester);
      final lock = await rig.locked();
      await tester.pumpWidget(_app(lock));
      await _frames(tester);
      await _type(tester, '1234');
      expect(_locked(tester), isFalse);

      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.paused);
      rig.clock.advance(const Duration(minutes: 2));
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await _frames(tester);
      expect(_locked(tester), isTrue);
      await lock.close();
    });

    testWidgets('iOS: a blur covers the app while it is not active', (
      tester,
    ) async {
      _phone(tester);
      debugDefaultTargetPlatformOverride = TargetPlatform.iOS;
      final lock = await rig.locked();
      await tester.pumpWidget(_app(lock));
      await _frames(tester);
      await _type(tester, '1234');
      final cover = find.byKey(const Key('lock.privacyCover'));
      expect(cover, findsNothing);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      await tester.pump();
      expect(cover, findsOneWidget);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await tester.pump();
      expect(cover, findsNothing);

      await lock.setHideInSwitcher(on: false);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      await tester.pump();
      expect(cover, findsNothing);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await lock.close();
      debugDefaultTargetPlatformOverride = null;
    });

    testWidgets('Android: FLAG_SECURE instead of a cover', (tester) async {
      _phone(tester);
      final lock = await rig.locked();
      expect(rig.privacy.calls, [true, true], reason: 'on enable, on load');
      await tester.pumpWidget(_app(lock));
      await _frames(tester);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      await tester.pump();
      expect(find.byKey(const Key('lock.privacyCover')), findsNothing);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await lock.close();
    });
  });

  group('App lock settings', () {
    GoRouter settingsRouter() => GoRouter(
      navigatorKey: rootNavigatorKey,
      initialLocation: LockPaths.settings,
      routes: lockRoutes(),
    );

    testWidgets('turning on: choose a PIN, confirm it', (tester) async {
      _phone(tester);
      final lock = rig.cubit();
      await lock.load();
      final router = settingsRouter();
      addTearDown(router.dispose);
      await tester.pumpWidget(_routerApp(lock, router));
      await _frames(tester);
      expect(find.byType(AppLockScreen), findsOneWidget);
      expect(find.byKey(const Key('lock.change')), findsNothing);

      await tester.tap(find.byKey(const Key('lock.enabled')));
      await _frames(tester);
      expect(find.text('Choose a PIN'), findsOneWidget);
      await _type(tester, '135');
      final next = find.byKey(const Key('lock.next'));
      await tester.tap(next);
      await _frames(tester);
      expect(find.text('Choose a PIN'), findsOneWidget, reason: 'too short');
      await _type(tester, '7');
      await tester.tap(next);
      await _frames(tester);
      expect(find.text('Confirm your PIN'), findsOneWidget);
      await _type(tester, '1357');
      await _frames(tester);

      expect(find.byType(AppLockScreen), findsOneWidget);
      expect(lock.state.enabled, isTrue);
      expect(lock.state.length, 4);
      expect(find.byKey(const Key('lock.change')), findsOneWidget);
      expect(find.text('Use Face ID'), findsOneWidget);
      await lock.close();
    });

    testWidgets('a confirm that differs starts again', (tester) async {
      _phone(tester);
      final lock = rig.cubit();
      await lock.load();
      final router = settingsRouter();
      addTearDown(router.dispose);
      await tester.pumpWidget(_routerApp(lock, router));
      await _frames(tester);
      await tester.tap(find.byKey(const Key('lock.enabled')));
      await _frames(tester);
      await _type(tester, '135790');
      expect(find.text('Confirm your PIN'), findsOneWidget);
      await _type(tester, '135791');
      expect(find.text('Choose a PIN'), findsOneWidget);
      expect(find.text("Didn't match. Try again."), findsOneWidget);
      expect(lock.state.enabled, isFalse);
      await lock.close();
    });

    testWidgets('turning off needs the current PIN', (tester) async {
      _phone(tester);
      final lock = await rig.locked();
      await lock.submit('1234');
      final router = settingsRouter();
      addTearDown(router.dispose);
      await tester.pumpWidget(_routerApp(lock, router));
      await _frames(tester);

      await tester.tap(find.byKey(const Key('lock.enabled')));
      await _frames(tester);
      expect(find.text('Enter current PIN'), findsOneWidget);
      await _type(tester, '4321');
      expect(find.text('Wrong PIN'), findsOneWidget);
      await _type(tester, '1234');
      await _frames(tester);
      expect(find.byType(AppLockScreen), findsOneWidget);
      expect(lock.state.enabled, isFalse);
      await lock.close();
    });

    testWidgets('lock after: picked from a sheet', (tester) async {
      _phone(tester);
      final lock = await rig.locked();
      await lock.submit('1234');
      final router = settingsRouter();
      addTearDown(router.dispose);
      await tester.pumpWidget(_routerApp(lock, router));
      await _frames(tester);
      expect(find.text('1 minute'), findsOneWidget);
      await tester.tap(find.byKey(const Key('lock.after')));
      await _frames(tester);
      await tester.tap(find.byKey(const Key('lock.after.fifteenMinutes')));
      await _frames(tester);
      expect(lock.state.settings.lockAfter, LockAfter.fifteenMinutes);
      expect(find.text('15 minutes'), findsOneWidget);
      await lock.close();
    });

    testWidgets('changing to a pattern (Android)', (tester) async {
      _phone(tester);
      final lock = await rig.locked();
      await lock.submit('1234');
      final router = settingsRouter();
      addTearDown(router.dispose);
      await tester.pumpWidget(_routerApp(lock, router));
      await _frames(tester);
      await tester.tap(find.byKey(const Key('lock.method')));
      await _frames(tester);
      await _type(tester, '1234');
      await _frames(tester);
      expect(find.text('Draw a pattern'), findsOneWidget);
      await _draw(tester, '0124');
      expect(find.text('Draw it again'), findsOneWidget);
      await _draw(tester, '0124');
      await _frames(tester);
      expect(lock.state.method, LockMethod.pattern);
      expect(find.text('Change pattern'), findsOneWidget);
      await lock.close();
    });
  });

  testWidgets('Settings → App lock in the real app', (tester) async {
    await pumpTestApp(
      tester,
      prefs: const {'demo.on': true},
      initialLocation: '/settings',
    );
    await tester.tap(find.byKey(const Key('settings.appLock')));
    await settle(tester);
    expect(find.byType(AppLockScreen), findsOneWidget);
    expect(find.text('Hide pictures on the lock screen'), findsOneWidget);
    await closeTestApp(tester);
    await resetTestApp();
  });
}
