import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/lock/lock_routes.dart';
import 'package:camstead/features/lock/presentation/cubit/app_lock_cubit.dart';
import 'package:camstead/features/lock/presentation/widgets/lock_offer.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

import '../../helpers/themed.dart';
import 'lock_fakes.dart';

void main() {
  tearDown(GetIt.I.reset);

  Future<void> frames(WidgetTester t, [int n = 8]) async {
    for (var i = 0; i < n; i++) {
      await t.pump(const Duration(milliseconds: 100));
    }
  }

  /// A cameras screen stand-in that offers, and a PIN setup that says done.
  GoRouter router(List<String> opened) => GoRouter(
    routes: [
      GoRoute(
        path: '/',
        builder: (context, state) => Scaffold(
          body: Center(
            child: TextButton(
              key: const Key('cameras'),
              onPressed: () => offerLockOnce(context),
              child: const Text('cameras'),
            ),
          ),
        ),
      ),
      GoRoute(
        path: LockPaths.setup,
        builder: (context, state) {
          opened.add(LockPaths.setup);
          return Scaffold(
            body: TextButton(
              key: const Key('pinSet'),
              onPressed: () => context.pop(true),
              child: const Text('set'),
            ),
          );
        },
      ),
    ],
  );

  Future<LockRig> register(AppLockCubit Function(LockRig) make) async {
    final rig = await LockRig.create();
    final lock = make(rig);
    await lock.load();
    GetIt.I
      ..registerSingleton<AppLockCubit>(lock)
      ..registerSingleton<LocalPrefs>(rig.prefs);
    return rig;
  }

  testWidgets('offered once: Not now, and not again', (tester) async {
    final rig = await register((r) => r.cubit());
    await tester.pumpWidget(themedRouterApp(router([])));
    await tester.tap(find.byKey(const Key('cameras')));
    await frames(tester);
    expect(find.text('Lock Camstead?'), findsOneWidget);
    // The phone has Face ID (the fake): it's named.
    expect(find.textContaining('Face ID'), findsOneWidget);
    await tester.tap(find.byKey(const Key('lockOffer.later')));
    await frames(tester);
    expect(rig.prefs.getBool(LocalPrefs.kLockOffered), isTrue);

    await tester.tap(find.byKey(const Key('cameras')));
    await frames(tester);
    expect(find.text('Lock Camstead?'), findsNothing);
  });

  testWidgets('Turn on: the PIN setup', (tester) async {
    final opened = <String>[];
    await register((r) => r.cubit());
    await tester.pumpWidget(themedRouterApp(router(opened)));
    await tester.tap(find.byKey(const Key('cameras')));
    await frames(tester);
    await tester.tap(find.byKey(const Key('lockOffer.on')));
    await frames(tester);
    expect(opened, [LockPaths.setup]);
  });

  testWidgets('already locked: not offered', (tester) async {
    final rig = await LockRig.create();
    final lock = await rig.locked();
    GetIt.I
      ..registerSingleton<AppLockCubit>(lock)
      ..registerSingleton<LocalPrefs>(rig.prefs);
    await tester.pumpWidget(themedRouterApp(router([])));
    await tester.tap(find.byKey(const Key('cameras')));
    await frames(tester);
    expect(find.text('Lock Camstead?'), findsNothing);
    expect(rig.prefs.getBool(LocalPrefs.kLockOffered), isTrue);
  });
}
