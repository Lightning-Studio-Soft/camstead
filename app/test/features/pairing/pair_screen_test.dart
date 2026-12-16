import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/presentation/cubit/pairing_cubit.dart';
import 'package:camstead/features/pairing/presentation/screens/pair_screen.dart';
import 'package:camstead/features/pairing/presentation/widgets/scanner_view.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';
import 'pair_flow_fake.dart';
import 'pair_link_test.dart' show link;
import 'pairing_cubit_test.dart' show paired;

Future<void> frames(WidgetTester t, [int n = 12]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

void phoneView(WidgetTester tester) {
  tester.view
    ..physicalSize = const Size(1170, 2532)
    ..devicePixelRatio = 3;
  addTearDown(tester.view.reset);
}

void main() {
  setUp(
    () => GetIt.I
      ..registerSingleton<ScannerBuilder>(
        (context, onCode) => const ScannerUnavailable(),
      )
      ..registerSingleton<PhoneHub>(const UnavailablePhoneHub()),
  );
  tearDown(GetIt.I.reset);

  Future<void> pasteLink(WidgetTester tester, String text) async {
    await tester.ensureVisible(find.byKey(const Key('pair.paste')));
    await tester.tap(find.byKey(const Key('pair.paste')));
    await frames(tester);
    await tester.enterText(find.byKey(const Key('pair.link')), text);
    await tester.tap(find.byKey(const Key('pair.submit')));
    await frames(tester);
  }

  testWidgets('a pasted link pairs; the screen says with which hub', (
    tester,
  ) async {
    phoneView(tester);
    await tester.pumpWidget(
      themedApp(
        BlocProvider(
          create: (_) =>
              PairingCubit(FakePairFlow.direct((l) async => Ok(paired(l)))),
          child: const PairView(),
        ),
      ),
    );
    await frames(tester);
    expect(find.text('Camera unavailable'), findsOneWidget);
    await pasteLink(tester, link());
    expect(find.text('Paired with Home'), findsOneWidget);
    expect(find.byKey(const Key('pair.open')), findsOneWidget);
  });

  testWidgets('junk text says it is not a Camstead code; scan again resets', (
    tester,
  ) async {
    phoneView(tester);
    await tester.pumpWidget(
      themedApp(
        BlocProvider(
          create: (_) => PairingCubit(
            FakePairFlow.direct((l) async => fail('no network call')),
          ),
          child: const PairView(),
        ),
      ),
    );
    await frames(tester);
    await pasteLink(tester, 'hello there');
    expect(find.text('Not a Camstead code'), findsOneWidget);
    expect(find.byKey(const Key('pair.retry')), findsNothing);
    await tester.tap(find.byKey(const Key('pair.scanAgain')));
    await frames(tester);
    expect(find.byKey(const Key('pair.paste')), findsOneWidget);
  });

  testWidgets('a certificate mismatch explains itself and offers a retry', (
    tester,
  ) async {
    phoneView(tester);
    await tester.pumpWidget(
      themedApp(
        BlocProvider(
          create: (_) => PairingCubit(
            FakePairFlow.direct(
              (l) async =>
                  const Err<PairedHub>(AppFailure(FailureKind.pinMismatch)),
            ),
          ),
          child: const PairView(),
        ),
      ),
    );
    await frames(tester);
    await pasteLink(tester, link());
    expect(find.text("Hub identity doesn't match"), findsOneWidget);
    expect(find.text('Scan the code on your own hub'), findsOneWidget);
    expect(find.byKey(const Key('pair.retry')), findsOneWidget);
  });

  // ---- access requests (ADR 0107)
  testWidgets('a hub with an owner: it waits; Paste link stays', (
    tester,
  ) async {
    phoneView(tester);
    final flow = FakePairFlow(start: (l) async => Ok(Waiting(pendingPair())));
    await tester.pumpWidget(
      themedApp(
        BlocProvider(
          create: (_) => PairingCubit(
            flow,
            clock: testClock,
            delay: (_) => Future<void>.delayed(const Duration(seconds: 1)),
          ),
          child: const PairView(),
        ),
      ),
    );
    await frames(tester);
    await pasteLink(tester, link());
    expect(find.byKey(const Key('pair.waiting')), findsOneWidget);
    expect(find.text('Waiting for approval'), findsOneWidget);
    expect(
      find.text("Approve it on the hub or an owner's phone"),
      findsOneWidget,
    );
    // Paste stays (finding 14): another link replaces the request.
    expect(find.byKey(const Key('pair.paste')), findsOneWidget);
    await pasteLink(tester, link());
    expect(flow.cancelled, 1, reason: 'the waiting request gave way');
    expect(find.byKey(const Key('pair.waiting')), findsOneWidget);
    await tester.tap(find.byKey(const Key('pair.cancel')));
    await frames(tester);
    expect(flow.cancelled, 2);
    expect(find.byKey(const Key('pair.paste')), findsOneWidget);
  });

  testWidgets('a wide window: the right column has what to do and Paste', (
    tester,
  ) async {
    // Two columns (ADR 0108) and Paste link in every state (finding 14):
    // the waiting state and Paste link share the right column.
    tester.view
      ..physicalSize = const Size(1400, 900)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final flow = FakePairFlow(start: (l) async => Ok(Waiting(pendingPair())));
    await tester.pumpWidget(
      themedApp(
        BlocProvider(
          create: (_) => PairingCubit(
            flow,
            clock: testClock,
            delay: (_) => Future<void>.delayed(const Duration(seconds: 1)),
          ),
          child: const PairView(),
        ),
      ),
    );
    await frames(tester);
    expect(find.byKey(const Key('pair.columns')), findsOneWidget);
    await pasteLink(tester, link());
    expect(find.byKey(const Key('pair.waiting')), findsOneWidget);
    expect(find.byKey(const Key('pair.paste')), findsOneWidget);
    await tester.tap(find.byKey(const Key('pair.cancel')));
    await frames(tester);
    expect(find.byKey(const Key('pair.paste')), findsOneWidget);
  });

  testWidgets('a hub with an owner: Cancel gives up', (tester) async {
    phoneView(tester);
    final flow = FakePairFlow(start: (l) async => Ok(Waiting(pendingPair())));
    await tester.pumpWidget(
      themedApp(
        BlocProvider(
          create: (_) => PairingCubit(
            flow,
            clock: testClock,
            delay: (_) => Future<void>.delayed(const Duration(seconds: 1)),
          ),
          child: const PairView(),
        ),
      ),
    );
    await frames(tester);
    await pasteLink(tester, link());
    await tester.tap(find.byKey(const Key('pair.cancel')));
    await frames(tester);
    expect(flow.cancelled, 1);
    expect(find.byKey(const Key('pair.paste')), findsOneWidget);
  });

  testWidgets('a declined request says so, and only scans again', (
    tester,
  ) async {
    phoneView(tester);
    await tester.pumpWidget(
      themedApp(
        BlocProvider(
          create: (_) => PairingCubit(
            FakePairFlow(
              start: (l) async => Ok(Waiting(pendingPair())),
              statuses: [
                const Ok(PairRequestStatus(state: PairRequestState.denied)),
              ],
            ),
            clock: testClock,
          ),
          child: const PairView(),
        ),
      ),
    );
    await frames(tester);
    await pasteLink(tester, link());
    expect(find.text('Request declined'), findsOneWidget);
    expect(find.byKey(const Key('pair.retry')), findsNothing);
    expect(find.byKey(const Key('pair.scanAgain')), findsOneWidget);
  });

  group('a link opened from outside the app', () {
    Future<int Function()> openLink(
      WidgetTester tester,
      AppOs os, {
      bool pinned = false,
    }) async {
      addTearDown(PlatformCaps.debugOverride(PlatformCaps(os, native: false)));
      var starts = 0;
      GetIt.I.registerFactory<PairingCubit>(
        () => PairingCubit(
          FakePairFlow(
            pinned: pinned,
            start: (l) async {
              starts++;
              return Ok(PairedNow(paired(l)));
            },
          ),
        ),
      );
      phoneView(tester);
      await tester.pumpWidget(themedApp(PairScreen(link: link())));
      await frames(tester);
      return () => starts;
    }

    testWidgets('a phone shows the hub and pairs only on Pair', (tester) async {
      final starts = await openLink(tester, AppOs.ios);
      expect(starts(), 0, reason: 'nothing sent before the tap');
      expect(find.byKey(const Key('pair.confirmCard')), findsOneWidget);
      expect(find.text('Pair with Home?'), findsOneWidget);
      expect(find.text('192.168.1.76:8443'), findsOneWidget);
      await tester.tap(find.byKey(const Key('pair.confirm')));
      await frames(tester);
      expect(starts(), 1);
      expect(find.text('Paired with Home'), findsOneWidget);
      expect(find.byKey(const Key('pair.open')), findsOneWidget);
    });

    testWidgets('a hub this phone has with another certificate: refused', (
      tester,
    ) async {
      final starts = await openLink(tester, AppOs.android, pinned: true);
      expect(starts(), 0);
      expect(find.byKey(const Key('pair.confirm')), findsNothing);
      expect(find.text('Hub already paired'), findsOneWidget);
      expect(find.text('Forget it in Settings to pair again'), findsOneWidget);
      expect(find.byKey(const Key('pair.retry')), findsNothing);
    });

    testWidgets('a computer waits for Pair (ADR 0109)', (tester) async {
      final starts = await openLink(tester, AppOs.windows);
      expect(starts(), 0);
      expect(find.byKey(const Key('pair.linkCard')), findsOneWidget);
      await tester.tap(find.byKey(const Key('pair.submit')));
      await frames(tester);
      expect(starts(), 1);
      expect(find.text('Paired with Home'), findsOneWidget);
    });
  });
}
