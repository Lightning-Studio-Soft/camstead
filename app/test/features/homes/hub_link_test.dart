import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/presentation/cubit/hub_link_cubit.dart';
import 'package:camstead/features/homes/presentation/widgets/hub_link_sheet.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';

import '../../helpers/themed.dart';
import '../account/account_fakes.dart';
import '../onboarding/setup_guide_cubit_test.dart' show RealHome;
import 'homes_fakes.dart';

/// A hub's home in the account, as the cloud lists it once linked.
Home homeOf(String hubId, {bool owner = true}) => Home(
  hubId: hubId,
  name: 'Home',
  publicKey: 'k',
  certFingerprint: 'f',
  lanAddresses: const [],
  linkedAt: DateTime.utc(2026),
  updatedAt: DateTime.utc(2026),
  owner: owner,
);

void main() {
  late FakeHomesRepository homes;
  late RealHome hub;
  Account? account;

  setUp(() {
    homes = FakeHomesRepository()..homeList = const Ok([]);
    hub = RealHome();
    account = sam;
  });

  HubLinkCubit build([RealHome? h]) {
    final c = HubLinkCubit(
      hub: h ?? hub,
      homes: homes,
      account: () async => account,
    );
    addTearDown(c.close);
    return c;
  }

  Future<HubLinkStatus> checked([RealHome? h]) async {
    final c = build(h);
    await c.check();
    return c.state.status;
  }

  group('whose the hub is', () {
    test('this account’s: the cloud lists it', () async {
      homes.homeList = Ok([homeOf(hub.hubId)]);
      expect(await checked(), HubLinkStatus.owned);
      // The hub's word isn't needed, so a member's device knows too.
      expect(
        await checked(RealHome(role: HubRole.member)),
        HubLinkStatus.owned,
      );
    });

    test('a home this account is only a member of isn’t its', () async {
      homes.homeList = Ok([homeOf(hub.hubId, owner: false)]);
      hub.accountState = const AccountLink(
        linked: true,
        email: 'k***@example.com',
      );
      expect(await checked(), HubLinkStatus.otherAccount);
      expect(
        await checked(RealHome(role: HubRole.member)),
        HubLinkStatus.notHubOwner,
      );
    });

    test('nobody’s, or another account’s', () async {
      expect(await checked(), HubLinkStatus.notLinked);
      hub.accountState = const AccountLink(
        linked: true,
        email: 'k***@example.com',
      );
      final c = build();
      await c.check();
      expect(c.state.status, HubLinkStatus.otherAccount);
      expect(c.state.linkedEmail, 'k***@example.com');
      expect(c.state.email, sam.email);
    });

    test('what’s in the way, each on its own', () async {
      expect(
        await checked(RealHome(role: HubRole.admin)),
        HubLinkStatus.notHubOwner,
      );
      hub.accountState = const AccountLink(linked: false, available: false);
      expect(await checked(), HubLinkStatus.hubNoCloud);
      homes.homeList = const Err(AppFailure(FailureKind.offline));
      expect(await checked(), HubLinkStatus.cloudOffline);
      account = null;
      expect(await checked(), HubLinkStatus.signedOut);
    });
  });

  test(
    'linking hands the hub a ticket; a failure can be tried again',
    () async {
      final c = build();
      await c.check();
      homes.ticket = const Err(AppFailure(FailureKind.offline));
      await c.link();
      expect(c.state.status, HubLinkStatus.notLinked);
      expect(c.state.failure?.kind, FailureKind.offline);
      expect(hub.accountState.linked, isFalse);

      homes.ticket = FakeHomesRepository().ticket;
      await c.link();
      expect(c.state.status, HubLinkStatus.owned);
      expect(hub.accountState.linked, isTrue);
    },
  );

  group('the sheet', () {
    late List<bool> answers;

    Future<void> open(WidgetTester tester, HubLinkCubit cubit) async {
      tester.view
        ..physicalSize = const Size(1170, 2532)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      answers = [];
      final router = GoRouter(
        routes: [
          GoRoute(
            path: '/',
            builder: (_, _) => Scaffold(
              body: BlocProvider.value(
                value: cubit,
                child: Builder(
                  builder: (context) => TextButton(
                    onPressed: () async =>
                        answers.add(await ensureHubLinked(context)),
                    child: const Text('go'),
                  ),
                ),
              ),
            ),
          ),
          GoRoute(
            path: AccountPaths.account,
            builder: (_, _) => const Scaffold(body: Text('account')),
          ),
        ],
      );
      addTearDown(router.dispose);
      await tester.pumpWidget(themedRouterApp(router));
      await tester.tap(find.text('go'));
      await tester.pumpAndSettle();
    }

    testWidgets('says whose account, links on the button only', (tester) async {
      await open(tester, build());
      expect(find.text('Link this hub?'), findsOneWidget);
      expect(find.text(sam.email!), findsOneWidget);
      expect(homes.calls, ['homes'], reason: 'nothing linked yet');
      await tester.tap(find.byKey(const Key('homes.hubLink.link')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('homes.hubLink')), findsNothing);
      expect(answers, [true]);
      // Linked already: straight on, no sheet.
      homes.homeList = Ok([homeOf(hub.hubId)]);
      await tester.tap(find.text('go'));
      await tester.pumpAndSettle();
      expect(answers, [true, true]);
    });

    testWidgets('Not now links nothing', (tester) async {
      await open(tester, build());
      await tester.tap(find.byKey(const Key('homes.hubLink.close')));
      await tester.pumpAndSettle();
      expect(answers, [false]);
      expect(hub.accountState.linked, isFalse);
    });

    testWidgets('another account’s: shows both, moves it', (tester) async {
      hub.accountState = const AccountLink(
        linked: true,
        email: 'k***@example.com',
      );
      await open(tester, build());
      expect(find.text('Linked to another account'), findsOneWidget);
      expect(find.text('k***@example.com'), findsOneWidget);
      expect(find.text(sam.email!), findsOneWidget);
      await tester.tap(find.byKey(const Key('homes.hubLink.move')));
      await tester.pumpAndSettle();
      expect(answers, [true]);
    });

    testWidgets('signed out: signs in, then goes on to Link', (tester) async {
      account = null;
      await open(tester, build());
      await tester.tap(find.byKey(const Key('homes.hubLink.signIn')));
      await tester.pumpAndSettle();
      expect(find.text('account'), findsOneWidget);
      account = sam;
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('homes.hubLink.link')), findsOneWidget);
    });

    testWidgets('offline: Retry asks again', (tester) async {
      homes.homeList = const Err(AppFailure(FailureKind.offline));
      await open(tester, build());
      expect(find.text("Can't reach Camstead"), findsOneWidget);
      homes.homeList = const Ok([]);
      await tester.tap(find.byKey(const Key('homes.hubLink.retry')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('homes.hubLink.link')), findsOneWidget);
    });

    testWidgets('not the hub’s owner: says who can, and Done', (tester) async {
      await open(tester, build(RealHome(role: HubRole.admin)));
      expect(find.text('Only the owner can link'), findsOneWidget);
      expect(find.text('Done'), findsOneWidget);
    });
  });
}
