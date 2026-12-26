import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/homes/data/rejoin_repository.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/presentation/cubit/account_link_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/alert_history_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/backup_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/claim_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/homes_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/hub_link_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/join_requests_cubit.dart';
import 'package:camstead/features/homes/presentation/screens/alert_history_screen.dart';
import 'package:camstead/features/homes/presentation/screens/backup_screen.dart';
import 'package:camstead/features/homes/presentation/screens/join_requests_screen.dart';
import 'package:camstead/features/homes/presentation/screens/restore_screen.dart';
import 'package:camstead/features/homes/presentation/widgets/claim_sheet.dart';
import 'package:camstead/features/homes/presentation/widgets/hub_homes_rows.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';
import '../account/account_fakes.dart';
import 'homes_fakes.dart';

Future<void> frames(WidgetTester t, [int n = 10]) async {
  for (var i = 0; i < n; i++) {
    await t.pump(const Duration(milliseconds: 100));
  }
}

/// A real hub of the home (not the demo).
class _HomeHub extends FakeHubRepository {
  _HomeHub() : super(clock: testClock, bundle: DiskBundle());

  @override
  bool get isDemo => false;
}

void main() {
  late FakeHomesRepository homes;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
    homes = FakeHomesRepository();
  });
  tearDown(GetIt.I.reset);

  void phoneView(WidgetTester tester) {
    tester.view
      ..physicalSize = const Size(1170, 2532)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
  }

  group('claim sheet', () {
    late Future<TakeOverChoice?> result;

    Future<void> open(WidgetTester tester) async {
      phoneView(tester);
      GetIt.I.registerFactory<ClaimCubit>(
        () => ClaimCubit(
          homes: homes,
          signedIn: () async => true,
          pushPublicKey: () async => 'x25519',
          deviceName: () async => 'Pixel 9',
        ),
      );
      await tester.pumpWidget(
        themedApp(
          Builder(
            builder: (context) => Scaffold(
              body: Center(
                child: CsButton(
                  key: const Key('open'),
                  label: 'Open',
                  onPressed: () => result = showClaimSheet(
                    context,
                    const ClaimDetail(ask: 'ask-ticket'),
                  ),
                ),
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.byKey(const Key('open')));
      await frames(tester);
    }

    testWidgets('Ask owner sends the request and closes', (tester) async {
      await open(tester);
      expect(find.byKey(const Key('claim.title')), findsOneWidget);
      await tester.tap(find.byKey(const Key('claim.ask')));
      await frames(tester);
      expect(homes.lastAsk?.ask, 'ask-ticket');
      expect(homes.lastAsk?.publicKey, 'x25519');
      expect(find.byKey(const Key('claim.title')), findsNothing);
      expect(await result, isNull, reason: 'nothing added');
    });

    testWidgets('Take over shows the reset steps, then adds again', (
      tester,
    ) async {
      await open(tester);
      await tester.tap(find.byKey(const Key('claim.takeOver')));
      await frames(tester);
      expect(find.byKey(const Key('claim.steps')), findsOneWidget);
      await tester.enterText(find.byKey(const Key('claim.password')), 'pw');
      await tester.tap(find.byKey(const Key('claim.addAgain')));
      await frames(tester);
      expect((await result)?.password, 'pw');
      expect(homes.calls, isEmpty, reason: 'no request to join');
    });
  });

  testWidgets('restore: away from home, Rejoin says so and offers Retry', (
    tester,
  ) async {
    phoneView(tester);
    final account = SeededAccount(AccountState(loaded: true, account: sam));
    addTearDown(account.close);
    var asked = 0;
    final cubit = HomesCubit(
      homes: homes,
      rejoin: (_) async {
        asked++;
        return const Err(RejoinRepository.notHome);
      },
      pairedIds: () => const [],
    );
    addTearDown(cubit.close);
    await tester.pumpWidget(
      themedApp(
        const RestoreView(),
        providers: [
          BlocProvider<AccountCubit>.value(value: account),
          BlocProvider<HomesCubit>.value(value: cubit),
        ],
      ),
    );
    await frames(tester);
    final home = fixtureHomes.single;
    expect(find.text(home.name), findsOneWidget);
    await tester.tap(find.byKey(Key('homes.rejoin.${home.hubId}')));
    await frames(tester);
    expect(asked, 1);
    expect(find.text('Connect to home Wi-Fi'), findsOneWidget);
    expect(find.text('Retry'), findsOneWidget);
  });

  testWidgets('restore with no homes: says to ask, and scans an invite', (
    tester,
  ) async {
    phoneView(tester);
    final account = SeededAccount(AccountState(loaded: true, account: sam));
    addTearDown(account.close);
    homes.homeList = const Ok([]);
    final cubit = HomesCubit(
      homes: homes,
      rejoin: (_) async => throw UnimplementedError(),
      pairedIds: () => const [],
    );
    addTearDown(cubit.close);
    final router = GoRouter(
      routes: [
        GoRoute(
          path: '/',
          builder: (_, _) => MultiBlocProvider(
            providers: [
              BlocProvider<AccountCubit>.value(value: account),
              BlocProvider<HomesCubit>.value(value: cubit),
            ],
            child: const RestoreView(),
          ),
        ),
        GoRoute(
          path: AppRoutes.pair,
          builder: (_, _) => const Scaffold(body: Text('pair')),
        ),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(themedRouterApp(router));
    await frames(tester);
    expect(find.text('No linked homes yet.'), findsOneWidget);
    expect(find.text('Ask the owner for an invite.'), findsOneWidget);
    expect(find.text('Rejoin works on home Wi-Fi.'), findsNothing);
    await tester.tap(find.byKey(const Key('restore.invite')));
    await frames(tester);
    expect(find.text('pair'), findsOneWidget);
  });

  // An iPhone stays signed in through a reinstall: it says as whom, and
  // another account can sign in instead.
  testWidgets('restore signed in: says who, and switches account', (
    tester,
  ) async {
    phoneView(tester);
    final account = SeededAccount(AccountState(loaded: true, account: sam));
    addTearDown(account.close);
    homes.homeList = const Ok([]);
    final cubit = HomesCubit(
      homes: homes,
      rejoin: (_) async => throw UnimplementedError(),
      pairedIds: () => const [],
    );
    addTearDown(cubit.close);
    await tester.pumpWidget(
      themedApp(
        const RestoreView(),
        providers: [
          BlocProvider<AccountCubit>.value(value: account),
          BlocProvider<HomesCubit>.value(value: cubit),
        ],
      ),
    );
    await frames(tester);
    expect(find.text('Signed in as sam@example.com'), findsOneWidget);
    await tester.tap(find.byKey(const Key('restore.switch')));
    await frames(tester);
    expect(account.state.signedIn, isFalse);
    expect(find.byKey(const Key('restore.signIn')), findsOneWidget);
    expect(find.byKey(const Key('restore.homes')), findsNothing);
  });

  testWidgets('Settings → Hub → Account links after a confirm', (tester) async {
    phoneView(tester);
    final hub = _HomeHub();
    final cubit = AccountLinkCubit(
      hub: hub,
      homes: homes,
      signedIn: () async => true,
    );
    await cubit.load();
    await tester.pumpWidget(
      themedApp(
        const Scaffold(body: CsGroup(children: [HubAccountRow()])),
        providers: [BlocProvider<AccountLinkCubit>.value(value: cubit)],
      ),
    );
    await frames(tester);
    expect(find.text('Not linked'), findsOneWidget);
    await tester.tap(find.byKey(const Key('hub.account')));
    await frames(tester);
    await tester.tap(find.byKey(const Key('hub.accountConfirm')));
    await frames(tester);
    expect(homes.calls, ['ticket']);
    expect(hub.accountState.linked, isTrue);
    expect(find.text('s***@example.com'), findsOneWidget);
    await cubit.close();
  });

  testWidgets('requests: approve as member on the paired hub', (tester) async {
    phoneView(tester);
    final approvals = <(String, HubRole)>[];
    final cubit = JoinRequestsCubit(
      homes: homes,
      approveOnHub: (hubId, id, approval) async {
        approvals.add((id, approval.role));
        return const Ok(null);
      },
      roleOn: (_) => HubRole.owner,
      openInvite: (_, _) async => null,
      pair: (_) async => const Err(AppFailure(FailureKind.unknown)),
    );
    await cubit.load();
    await tester.pumpWidget(
      themedApp(
        const JoinRequestsView(),
        providers: [BlocProvider<JoinRequestsCubit>.value(value: cubit)],
      ),
    );
    await frames(tester);
    final r = fixtureRequests.incoming.single;
    await tester.tap(find.byKey(Key('requests.in.${r.id}')));
    await frames(tester);
    await tester.tap(find.text('Member'));
    await frames(tester, 3);
    await tester.tap(find.byKey(const Key('requests.approve')));
    await frames(tester);
    expect(approvals, [(r.id, HubRole.member)]);
    expect(
      find.descendant(
        of: find.byKey(Key('requests.in.${r.id}')),
        matching: find.text('Approved'),
      ),
      findsOneWidget,
    );
    await cubit.close();
  });

  testWidgets('backup: the first time, the code shows before anything is on', (
    tester,
  ) async {
    phoneView(tester);
    final hub = _HomeHub()
      ..accountState = AccountLink(linked: true, linkedAt: testNow);
    final codes = memoryCodes();
    final cubit = BackupCubit(
      hub: hub,
      homes: homes,
      codes: codes,
      accountId: () async => 'acct',
      swap: (_) async {},
    );
    await cubit.load();
    await tester.pumpWidget(
      themedApp(
        const BackupView(),
        providers: [BlocProvider<BackupCubit>.value(value: cubit)],
      ),
    );
    await frames(tester);
    await tester.tap(find.byKey(const Key('backup.switch')));
    await frames(tester);
    expect(find.byKey(const Key('code.value')), findsOneWidget);
    expect(hub.backupKey, isNull);
    await tester.tap(find.byKey(const Key('code.saved')));
    await frames(tester);
    expect(hub.backupKey, isNotNull);
    expect(await codes.read('acct'), isNotNull);
    expect(cubit.state.enabled, isTrue);
    expect(find.byKey(const Key('backup.code')), findsOneWidget);
    unawaited(cubit.close());
  });

  testWidgets('backup off asks about the cloud copy', (tester) async {
    phoneView(tester);
    final hub = _HomeHub()
      ..accountState = AccountLink(linked: true, linkedAt: testNow)
      ..backupState = BackupSettings(enabled: true, lastAt: testNow);
    homes.backupList = Ok([
      BackupMeta.fromJson({...fixtureBackup.toJson(), 'hubId': hub.hubId}),
    ]);
    final cubit = BackupCubit(
      hub: hub,
      homes: homes,
      codes: memoryCodes(),
      accountId: () async => 'acct',
      swap: (_) async {},
    );
    await cubit.load();
    await tester.pumpWidget(
      themedApp(
        const BackupView(),
        providers: [BlocProvider<BackupCubit>.value(value: cubit)],
      ),
    );
    await frames(tester);
    final toggle = find.byKey(const Key('backup.switch'));

    // Closed without an answer: nothing changes.
    await tester.tap(toggle);
    await frames(tester);
    expect(find.text('Turn off backup?'), findsOneWidget);
    await tester.tapAt(const Offset(20, 20));
    await frames(tester);
    expect(find.text('Turn off backup?'), findsNothing);
    expect(hub.backupState.enabled, isTrue);

    // Kept: it's there to see.
    await tester.tap(toggle);
    await frames(tester);
    await tester.tap(find.text('Keep copy'));
    await frames(tester);
    expect(hub.backupState.enabled, isFalse);
    expect(homes.calls, isNot(contains('deleteBackup ${hub.hubId}')));
    final copy = find.byKey(const Key('backup.copy'));
    expect(copy, findsOneWidget);

    // Deleted later, from its row.
    await tester.tap(copy);
    await frames(tester);
    expect(find.text('Delete cloud copy?'), findsOneWidget);
    await tester.tap(find.byKey(const Key('backup.copyDelete')));
    await frames(tester);
    expect(homes.calls, contains('deleteBackup ${hub.hubId}'));
    expect(copy, findsNothing);
    unawaited(cubit.close());
  });

  testWidgets('backup: "Link the hub first" comes with Link', (tester) async {
    phoneView(tester);
    final hub = _HomeHub();
    homes.homeList = const Ok([]);
    final cubit = BackupCubit(
      hub: hub,
      homes: homes,
      codes: memoryCodes(),
      accountId: () async => 'acct',
      swap: (_) async {},
    );
    final link = HubLinkCubit(hub: hub, homes: homes, account: () async => sam);
    await cubit.load();
    await link.check();
    await tester.pumpWidget(
      themedApp(
        const BackupView(),
        providers: [
          BlocProvider<BackupCubit>.value(value: cubit),
          BlocProvider<HubLinkCubit>.value(value: link),
        ],
      ),
    );
    await frames(tester);
    expect(find.text('Link the hub first'), findsOneWidget);
    await tester.tap(find.byKey(const Key('homes.hubLink.open')));
    await frames(tester);
    await tester.tap(find.byKey(const Key('homes.hubLink.link')));
    await frames(tester, 30);
    expect(find.byKey(const Key('homes.hubLink.card')), findsNothing);
    expect(cubit.state.linked, isTrue);
    expect(find.text('Link the hub first'), findsNothing);
    unawaited(cubit.close());
    unawaited(link.close());
  });

  testWidgets('alert history: "Link the hub first" comes with Link', (
    tester,
  ) async {
    phoneView(tester);
    final hub = _HomeHub();
    homes.homeList = const Ok([]);
    final cubit = AlertHistoryCubit(
      hub: hub,
      homes: homes,
      secrets: MemorySecretStore(),
    );
    final link = HubLinkCubit(hub: hub, homes: homes, account: () async => sam);
    await cubit.load();
    await link.check();
    expect(cubit.state.off, HistoryOff.notLinked);
    await tester.pumpWidget(
      themedApp(
        const AlertHistoryView(),
        providers: [
          BlocProvider<AlertHistoryCubit>.value(value: cubit),
          BlocProvider<HubLinkCubit>.value(value: link),
        ],
      ),
    );
    await frames(tester);
    expect(find.text('Link the hub first'), findsOneWidget);
    final reads = homes.calls.where((c) => c.startsWith('history ')).length;
    await tester.tap(find.byKey(const Key('history.action')));
    await frames(tester);
    await tester.tap(find.byKey(const Key('homes.hubLink.link')));
    await frames(tester, 30);
    expect(hub.accountState.linked, isTrue);
    expect(
      homes.calls.where((c) => c.startsWith('history ')).length,
      reads + 1,
      reason: 'read again once linked',
    );
    unawaited(cubit.close());
    unawaited(link.close());
  });
}
