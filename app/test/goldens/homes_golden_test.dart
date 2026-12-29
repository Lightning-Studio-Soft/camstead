import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/nearby_hubs.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/account/presentation/screens/account_screen.dart';
import 'package:camstead/features/homes/domain/homes_crypto.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/domain/plus_gate.dart';
import 'package:camstead/features/homes/presentation/cubit/account_link_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/alert_history_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/ask_home_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/backup_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/claim_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/homes_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/hub_link_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/join_requests_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/settings_sync_cubit.dart';
import 'package:camstead/features/homes/presentation/screens/alert_history_screen.dart';
import 'package:camstead/features/homes/presentation/screens/backup_screen.dart';
import 'package:camstead/features/homes/presentation/screens/first_sign_in_screen.dart';
import 'package:camstead/features/homes/presentation/screens/join_requests_screen.dart';
import 'package:camstead/features/homes/presentation/screens/restore_screen.dart';
import 'package:camstead/features/homes/presentation/widgets/claim_sheet.dart';
import 'package:camstead/features/homes/presentation/widgets/hub_link_sheet.dart';
import 'package:camstead/features/homes/presentation/widgets/recovery_code_sheet.dart';
import 'package:camstead/features/pairing/presentation/screens/welcome_screen.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/hub_settings_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/hub_settings_screen.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../features/account/account_fakes.dart';
import '../features/homes/homes_fakes.dart';
import '../features/plans/plans_fakes.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _SeededHomes extends HomesCubit {
  _SeededHomes(HomesState s)
    : super(
        homes: FakeHomesRepository(),
        rejoin: (_) async => throw UnimplementedError(),
        pairedIds: () => const [],
      ) {
    emit(s);
  }

  @override
  Future<void> load() async {}
}

class _SeededSync extends SettingsSyncCubit {
  _SeededSync(SettingsSyncState s, LocalPrefs prefs)
    : super(
        homes: FakeHomesRepository(),
        appearance: FakeAppearance(),
        prefs: prefs,
        accountId: () async => 'acct',
      ) {
    emit(s);
  }
}

class _SeededClaim extends ClaimCubit {
  _SeededClaim(ClaimState s)
    : super(
        homes: FakeHomesRepository(),
        signedIn: () async => true,
        pushPublicKey: () async => '',
        deviceName: () async => '',
      ) {
    emit(s);
  }
}

class _SeededRequests extends JoinRequestsCubit {
  _SeededRequests(JoinRequestsState s)
    : super(
        homes: FakeHomesRepository(),
        approveOnHub: (_, _, _) async => null,
        roleOn: (_) => HubRole.owner,
        openInvite: (_, _) async => null,
        pair: (_) async => throw UnimplementedError(),
        accessOn: (_) async => null,
        inviteOnHub: (_, _) async => null,
        clock: testClock,
      ) {
    emit(s);
  }
}

class _SeededAsk extends AskHomeCubit {
  _SeededAsk(AskHomeState s)
    : super(
        homes: FakeHomesRepository(),
        find: (_, {required wider}) async => const [],
        pairedIds: () => const [],
        publicKey: () async => '',
        deviceName: () async => '',
        openInvite: (_, _) async => null,
        pair: (_) async => throw UnimplementedError(),
      ) {
    emit(s);
  }

  @override
  Future<void> start({int times = AskHomeCubit.looks}) async {}
}

class _SeededBackup extends BackupCubit {
  _SeededBackup(BackupState s, HubRepository hub)
    : super(
        hub: hub,
        homes: FakeHomesRepository(),
        codes: memoryCodes(),
        accountId: () async => 'acct',
        swap: (_) async {},
      ) {
    emit(s);
  }
}

class _SeededHistory extends AlertHistoryCubit {
  _SeededHistory(AlertHistoryState s, HubRepository hub)
    : super(
        hub: hub,
        homes: FakeHomesRepository(),
        secrets: MemorySecretStore(),
      ) {
    emit(s);
  }
}

class _SeededHubSettings extends HubSettingsCubit {
  _SeededHubSettings(super._hub, HubSettingsState s) {
    emit(s);
  }
}

class _SeededLink extends AccountLinkCubit {
  _SeededLink(AccountLinkState s, HubRepository hub)
    : super(
        hub: hub,
        homes: FakeHomesRepository(),
        signedIn: () async => true,
      ) {
    emit(s);
  }
}

/// A real hub of the home (not the demo): the account rows show.
class _HomeHub extends FakeHubRepository {
  _HomeHub() : super(clock: testClock, bundle: DiskBundle());

  @override
  bool get isDemo => false;

  @override
  HubLink get link => HubLink.online;
}

class _SeededHubLink extends HubLinkCubit {
  _SeededHubLink(HubLinkState s)
    : super(
        hub: FakeHubRepository(clock: testClock, bundle: DiskBundle()),
        homes: FakeHomesRepository(),
        account: () async => null,
      ) {
    emit(s);
  }
}

/// A sheet as it sits over a screen.
Widget _sheet(Widget child, {String? title}) => Builder(
  builder: (context) {
    final t = context.cs;
    return Scaffold(
      body: Container(
        color: t.colors.scrim.withValues(alpha: 0.45),
        alignment: Alignment.bottomCenter,
        child: Material(
          color: t.colors.surfaceRaised,
          shape: RoundedRectangleBorder(borderRadius: t.radii.sheetTopBr),
          child: Padding(
            padding: const EdgeInsets.only(top: CsSpace.s24),
            child: CsSheet(title: title, scrollable: true, child: child),
          ),
        ),
      ),
    );
  },
);

final _code = RecoveryCode.fromBytes(List.generate(20, (i) => i * 13 % 256));

/// Restore, the account's homes, claims, join requests, backups and alert
/// history (contracts/homes.md), in the three themes at 1× and 2× text.
void main() {
  late LocalPrefs prefs;
  final hub = fakeHub();
  final homeHub = _HomeHub();
  final homes = fixtureHomes.single;
  final more = [
    homes,
    Home(
      hubId: 'cabin',
      name: 'Cabin',
      publicKey: homes.publicKey,
      certFingerprint: homes.certFingerprint,
      lanAddresses: const ['10.0.0.4:8443'],
      linkedAt: testNow,
      updatedAt: testNow,
    ),
    Home(
      hubId: 'studio',
      name: 'Studio',
      publicKey: homes.publicKey,
      certFingerprint: homes.certFingerprint,
      lanAddresses: const ['10.0.0.5:8443'],
      linkedAt: testNow,
      updatedAt: testNow,
    ),
  ];
  final homesState = HomesState(
    homes: more,
    paired: {homes.hubId},
    notHome: const {'cabin'},
    incoming: 1,
  );

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    GetIt.I
      ..unregister<Env>()
      ..registerSingleton<Env>(
        const Env(
          name: 'test',
          devMenu: true,
          demoLiveEvents: false,
          cloudUrl: 'https://api.example',
        ),
      )
      // A build with Plus on sale: "Needs Plus" offers "Get Plus".
      ..registerSingleton<PlusGate>(PlusGate(open: (_) {}))
      // Sam's account is on the free plan.
      ..registerSingleton<PlansCubit>(SeededPlans(plansState()));
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'welcome restore',
    (spec, scale) => phone(spec: spec, scale: scale, const WelcomeScreen()),
  );

  // The link a cloud plan needs (2026-12-14): whose account, one button.
  for (final (name, state) in [
    (
      'hub link sheet',
      const HubLinkState(
        status: HubLinkStatus.notLinked,
        email: 'sam@example.com',
      ),
    ),
    (
      'hub link other account',
      const HubLinkState(
        status: HubLinkStatus.otherAccount,
        email: 'sam@example.com',
        linkedEmail: 'k***@example.com',
      ),
    ),
    (
      'hub link not owner',
      const HubLinkState(status: HubLinkStatus.notHubOwner),
    ),
  ]) {
    screenGolden(
      name,
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        providers: [
          BlocProvider<HubLinkCubit>(create: (_) => _SeededHubLink(state)),
        ],
        _sheet(const HubLinkBody()),
      ),
    );
  }
  screenGolden(
    'restore sign in',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<AccountCubit>(
          create: (_) => SeededAccount(
            const AccountState(loaded: true, googleAvailable: true),
          ),
        ),
        BlocProvider<HomesCubit>(
          create: (_) => _SeededHomes(const HomesState()),
        ),
      ],
      const RestoreView(),
    ),
  );

  // Nobody gave the hub this account (ADR 0126): the way in is an invite.
  screenGolden(
    'restore empty',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<AccountCubit>(
          create: (_) =>
              SeededAccount(AccountState(loaded: true, account: sam)),
        ),
        BlocProvider<HomesCubit>(
          create: (_) => _SeededHomes(const HomesState(homes: [])),
        ),
      ],
      const RestoreView(),
    ),
  );

  // Nobody gave the hub this account, at home (ADR 0127): ask its owner.
  for (final (name, state) in [
    (
      'restore ask',
      const AskHomeState(
        step: AskHomeStep.found,
        hubs: [NearbyHub(id: 'h1', name: 'Home')],
      ),
    ),
    (
      'restore ask many',
      const AskHomeState(
        step: AskHomeStep.found,
        hubs: [
          NearbyHub(id: 'h1', name: 'Home'),
          NearbyHub(id: 'h2', name: 'Workshop'),
        ],
        closed: {'h2'},
      ),
    ),
    ('restore ask nothing', const AskHomeState(step: AskHomeStep.nothing)),
    (
      'restore ask waiting',
      AskHomeState(
        step: AskHomeStep.waiting,
        request: fixtureHomeRequests.outgoing.first,
      ),
    ),
    (
      'restore ask approved',
      AskHomeState(
        step: AskHomeStep.approved,
        request: fixtureHomeRequests.outgoing.first,
      ),
    ),
  ]) {
    screenGolden(
      name,
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        providers: [
          BlocProvider<AccountCubit>(
            create: (_) =>
                SeededAccount(AccountState(loaded: true, account: sam)),
          ),
          BlocProvider<HomesCubit>(
            create: (_) => _SeededHomes(const HomesState(homes: [])),
          ),
          BlocProvider<AskHomeCubit>(create: (_) => _SeededAsk(state)),
        ],
        const RestoreView(),
      ),
      // Waiting spins: fixed frames, no settling.
      pump: state.step == AskHomeStep.waiting ? precacheThenPump(4) : null,
    );
  }

  // An iPhone may have refused the app the local network.
  group('on an iPhone', () {
    late VoidCallback reset;
    setUp(
      () => reset = PlatformCaps.debugOverride(
        const PlatformCaps(AppOs.ios, native: false),
      ),
    );
    tearDown(() => reset());
    screenGolden(
      'restore ask nothing iphone',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        providers: [
          BlocProvider<AccountCubit>(
            create: (_) =>
                SeededAccount(AccountState(loaded: true, account: sam)),
          ),
          BlocProvider<HomesCubit>(
            create: (_) => _SeededHomes(const HomesState(homes: [])),
          ),
          BlocProvider<AskHomeCubit>(
            create: (_) =>
                _SeededAsk(const AskHomeState(step: AskHomeStep.nothing)),
          ),
        ],
        const RestoreView(),
      ),
    );
  });

  // The first run's question (ADR 0126), before a hub and after pairing.
  for (final paired in [false, true]) {
    screenGolden(
      paired ? 'first sign in paired' : 'first sign in',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        providers: [
          BlocProvider<AccountCubit>(
            create: (_) => SeededAccount(
              const AccountState(
                loaded: true,
                appleAvailable: true,
                googleAvailable: true,
              ),
            ),
          ),
          BlocProvider<HomesCubit>(
            create: (_) => _SeededHomes(const HomesState()),
          ),
        ],
        FirstSignInView(paired: paired),
      ),
    );
  }
  screenGolden(
    'first sign in homes',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<AccountCubit>(
          create: (_) =>
              SeededAccount(AccountState(loaded: true, account: sam)),
        ),
        BlocProvider<HomesCubit>(
          create: (_) => _SeededHomes(HomesState(homes: [homes])),
        ),
      ],
      const FirstSignInView(),
    ),
  );

  screenGolden(
    'restore homes',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<AccountCubit>(
          create: (_) =>
              SeededAccount(AccountState(loaded: true, account: sam)),
        ),
        BlocProvider<HomesCubit>(
          create: (_) => _SeededHomes(
            HomesState(
              homes: more,
              notHome: const {'cabin'},
              rejoining: 'studio',
            ),
          ),
        ),
      ],
      const RestoreView(),
    ),
    // A rejoin in progress spins: fixed frames, no settling.
    pump: precacheThenPump(4),
  );

  screenGolden(
    'account homes',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      providers: [
        BlocProvider<AccountCubit>(
          create: (_) => SeededAccount(
            AccountState(loaded: true, account: sam, devices: samDevices),
          ),
        ),
        BlocProvider<HomesCubit>(create: (_) => _SeededHomes(homesState)),
        BlocProvider<SettingsSyncCubit>(
          create: (_) =>
              _SeededSync(const SettingsSyncState(needsPlus: true), prefs),
        ),
      ],
      const AccountView(homes: true),
    ),
  );

  for (final (name, resetting) in [
    ('claim sheet', false),
    ('claim sheet reset', true),
  ]) {
    screenGolden(
      name,
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        providers: [
          BlocProvider<ClaimCubit>(
            create: (_) => _SeededClaim(const ClaimState()),
          ),
        ],
        _sheet(
          ClaimSheet(
            claim: const ClaimDetail(ask: 'ask'),
            resetting: resetting,
          ),
        ),
      ),
    );
  }

  screenGolden(
    'join requests',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<JoinRequestsCubit>(
          create: (_) => _SeededRequests(
            JoinRequestsState(loading: false, requests: fixtureRequests),
          ),
        ),
      ],
      const JoinRequestsView(),
    ),
  );

  // Someone asks to join the whole home (ADR 0127): the list, and the sheet
  // an invite's access is chosen in.
  screenGolden(
    'join requests home',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<JoinRequestsCubit>(
          create: (_) => _SeededRequests(
            JoinRequestsState(loading: false, requests: fixtureHomeRequests),
          ),
        ),
      ],
      const JoinRequestsView(),
    ),
  );

  screenGolden(
    'backup',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<BackupCubit>(
          create: (_) => _SeededBackup(
            BackupState(
              loading: false,
              linked: true,
              accountId: 'acct',
              cameraCount: 4,
              storedCode: _code,
              settings: BackupSettings(
                enabled: true,
                keyId: 'k',
                lastAt: testNow.subtract(const Duration(hours: 3)),
              ),
            ),
            hub,
          ),
        ),
      ],
      const BackupView(),
    ),
  );

  // Off with the copy kept: it shows, with Delete.
  screenGolden(
    'backup off',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<BackupCubit>(
          create: (_) => _SeededBackup(
            BackupState(
              loading: false,
              linked: true,
              accountId: 'acct',
              cameraCount: 4,
              storedCode: _code,
              copy: fixtureBackups.last,
              settings: BackupSettings(
                enabled: false,
                keyId: 'k',
                lastAt: testNow.subtract(const Duration(hours: 3)),
              ),
            ),
            hub,
          ),
        ),
      ],
      const BackupView(),
    ),
  );

  for (final (name, off) in [
    ('backup off sheet', true),
    ('backup copy sheet', false),
  ]) {
    screenGolden(
      name,
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        Builder(
          builder: (context) {
            final l = context.l10n;
            return _sheet(
              title: off ? l.homesBackupOffTitle : l.homesCopyTitle,
              CsConfirmBody(
                helper: off ? l.homesBackupOffHelper : l.homesCopyHelper,
                confirmLabel: l.homesCopyDelete,
                cancelLabel: l.homesCopyKeep,
              ),
            );
          },
        ),
      ),
    );
  }

  screenGolden(
    'backup restore',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      providers: [
        BlocProvider<BackupCubit>(
          create: (_) => _SeededBackup(
            BackupState(
              loading: false,
              linked: false,
              accountId: 'acct',
              cameraCount: 0,
              settings: const BackupSettings(
                enabled: false,
                lastError: BackupError.notLinked,
              ),
              backups: fixtureBackups,
              restoreFailure: const AppFailure(
                FailureKind.invalidRequest,
                code: 'bad_backup',
              ),
            ),
            hub,
          ),
        ),
      ],
      const BackupView(),
    ),
  );

  screenGolden(
    'backup needs plus',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<BackupCubit>(
          create: (_) => _SeededBackup(
            const BackupState(
              loading: false,
              linked: true,
              accountId: 'acct',
              cameraCount: 4,
              settings: BackupSettings(
                enabled: true,
                lastError: BackupError.planRequired,
              ),
            ),
            hub,
          ),
        ),
      ],
      const BackupView(),
    ),
  );

  screenGolden(
    'recovery code',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      Builder(
        builder: (context) => _sheet(
          RecoveryCodeView(code: _code, isNew: true),
          title: 'Save your recovery code',
        ),
      ),
    ),
  );

  final items = [
    for (final (i, e) in DemoHub.events(testNow).take(6).indexed)
      HistoryItem(
        id: e.id,
        at: e.startedAt,
        cameraName: ['Front Door', 'Garden', 'Driveway'][i % 3],
        kind: e.kind,
        ring: i == 1,
      ),
  ];

  screenGolden(
    'alert history',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      providers: [
        BlocProvider<AlertHistoryCubit>(
          create: (_) => _SeededHistory(
            AlertHistoryState(loading: false, items: items, nextBefore: 'n'),
            hub,
          ),
        ),
      ],
      const AlertHistoryView(),
    ),
  );

  // Free keeps the last day, with what Plus keeps (finding 24).
  screenGolden(
    'alert history last day',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      providers: [
        BlocProvider<AlertHistoryCubit>(
          create: (_) => _SeededHistory(
            AlertHistoryState(
              loading: false,
              items: items.take(3).toList(),
              days: 1,
            ),
            hub,
          ),
        ),
      ],
      const AlertHistoryView(),
    ),
  );

  screenGolden(
    'alert history last day empty',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<AlertHistoryCubit>(
          create: (_) => _SeededHistory(
            const AlertHistoryState(loading: false, days: 1),
            hub,
          ),
        ),
      ],
      const AlertHistoryView(),
    ),
  );

  screenGolden(
    'alert history needs plus',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<AlertHistoryCubit>(
          create: (_) => _SeededHistory(
            const AlertHistoryState(loading: false, off: HistoryOff.needsPlus),
            hub,
          ),
        ),
      ],
      const AlertHistoryView(),
    ),
  );

  // Its one way on: Link.
  screenGolden(
    'alert history not linked',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<AlertHistoryCubit>(
          create: (_) => _SeededHistory(
            const AlertHistoryState(loading: false, off: HistoryOff.notLinked),
            hub,
          ),
        ),
      ],
      const AlertHistoryView(),
    ),
  );

  screenGolden(
    'hub settings linked',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      providers: [
        BlocProvider<HubSettingsCubit>(
          create: (_) => _SeededHubSettings(
            homeHub,
            HubSettingsState(
              loading: false,
              hub: DemoHub.hub(testNow, cameraCount: 4),
              devices: DemoHub.devices(testNow),
              groups: DemoHub.groups(),
            ),
          ),
        ),
        BlocProvider<AccountLinkCubit>(
          create: (_) => _SeededLink(
            AccountLinkState(
              loading: false,
              link: AccountLink(
                linked: true,
                email: 's***@example.com',
                linkedAt: testNow,
              ),
            ),
            homeHub,
          ),
        ),
      ],
      const HubSettingsView(homes: true),
    ),
  );
}
