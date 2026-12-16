import 'dart:async';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/plans/data/hub_plan_sync.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';
import 'package:camstead/features/plans/domain/plan_purchases.dart';
import 'package:camstead/features/plans/domain/purchases.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/fakes.dart';
import '../account/account_fakes.dart';
import 'plans_fakes.dart';

PairedHub _paired(String id, {HubRole role = HubRole.owner}) => PairedHub(
  id: id,
  name: 'Home',
  addresses: const [],
  fingerprint: fakeB64,
  publicKey: fakeB64,
  deviceId: 'd1',
  role: role,
  pairedAt: testNow,
);

/// Counts the asks that reached hub [id]; the test unplugs it.
class _Hub extends FakeHubRepository {
  _Hub(this.id, this.net, {required super.role})
    : super(clock: testClock, bundle: DiskBundle());

  final String id;
  final _Net net;
  final _link = StreamController<HubUpdate>.broadcast();

  @override
  Stream<HubUpdate> get updates => _link.stream;

  @override
  Future<Result<CloudRecording>> refreshCloudRecording() async {
    if (net.down.contains(id)) {
      return const Err(AppFailure(FailureKind.offline));
    }
    net.asked.add(id);
    return await super.refreshCloudRecording();
  }

  void online() => _link.add(const LinkChanged(HubLink.online));
}

class _Net {
  final down = <String>{};
  final asked = <String>[];
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  late AppDatabase db;
  late HubSessions sessions;
  late LocalPrefs prefs;
  late FakePlansRepository cloud;
  late FakePlanPurchases store;
  late AccountCubit account;
  late PlansCubit plans;
  late HubPlanSync sync;
  late _Net net;
  late List<_Hub> opened;

  Future<void> settle() async {
    for (var i = 0; i < 20; i++) {
      await Future<void>.delayed(Duration.zero);
    }
  }

  HubPlanSync build() => HubPlanSync(
    sessions: sessions,
    plans: plans,
    account: account,
    prefs: prefs,
    clock: testClock,
  );

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    db = AppDatabase.memory();
    net = _Net();
    opened = [];
    sessions = HubSessions(
      store: HubStore(dao: db.hubsDao, secrets: MemorySecretStore()),
      prefs: prefs,
      open:
          (
            hub,
            token, {
            required onAddressChanged,
            required onUnauthorized,
            required onReachChanged,
          }) {
            final h = _Hub(hub.id, net, role: hub.role);
            opened.add(h);
            return h;
          },
      openDemo: fakeHub,
    );
    cloud = FakePlansRepository();
    store = FakePlanPurchases();
    account = SeededAccount(AccountState(loaded: true, account: sam));
    plans = PlansCubit(repository: cloud, purchases: store, account: account);
    sync = build();
  });
  tearDown(() async {
    await sync.dispose();
    await plans.close();
    sessions.dispose();
    await db.close();
  });

  /// A free account with [hubs] paired, told so already.
  Future<void> home({List<PairedHub>? hubs}) async {
    for (final h in hubs ?? [_paired('home')]) {
      await sessions.addPaired(h, 'token');
    }
    sync.start();
    await plans.start();
    await settle();
    net.asked.clear();
  }

  void sell(Entitlements e) =>
      cloud.onSubmit = (p, _) =>
          Ok(PurchaseResult(productId: p.productId, entitlements: e));

  test('bought in the store with the hub linked: it asks at once', () async {
    await home();
    sell(cloudAi);
    await plans.buy(PlanProducts.aiMonthly);
    store.report([applePurchase(PlanProducts.aiMonthly)]);
    await settle();
    expect(net.asked, ['home']);
    // Read again, the same plan: nothing to say.
    cloud.entitlementsResult = Ok(cloudAi);
    await plans.load();
    await settle();
    expect(net.asked, ['home']);
  });

  test('restored, upgraded, ended and back: each is told', () async {
    await home();
    sell(unlimited30);
    store.owned = [
      applePurchase(
        PlanProducts.unlimited30Monthly,
        status: StorePurchaseStatus.restored,
      ),
    ];
    await plans.restore();
    await settle();
    expect(net.asked, hasLength(1), reason: 'restored');
    for (final (what, e) in [
      ('upgraded', cloudAi),
      ('ended', plusExpired),
      ('back', cloudAi),
      ('downgraded, or granted', plusActive),
    ]) {
      net.asked.clear();
      cloud.entitlementsResult = Ok(e);
      await plans.load();
      await settle();
      expect(net.asked, ['home'], reason: what);
    }
  });

  test('a hub that is away is told when it is next reached', () async {
    await home();
    net.down.add('home');
    cloud.entitlementsResult = Ok(cloudAi);
    await plans.load();
    await settle();
    expect(net.asked, isEmpty);
    net.down.clear();
    opened.last.online();
    await settle();
    expect(net.asked, ['home']);
    opened.last.online();
    await settle();
    expect(net.asked, ['home'], reason: 'once');
  });

  test('and after the app was closed meanwhile', () async {
    await home();
    net.down.add('home');
    cloud.entitlementsResult = Ok(cloudAi);
    await plans.load();
    await settle();
    await sync.dispose();
    net.down.clear();
    sync = build()..start();
    await settle();
    expect(net.asked, ['home']);
    await sync.dispose();
    sync = build()..start();
    await settle();
    expect(net.asked, ['home'], reason: 'it was told');
  });

  test('every hub this phone owns, never one it only uses', () async {
    await home(
      hubs: [
        _paired('cabin'),
        _paired('friend', role: HubRole.member),
        _paired('home'),
      ],
    );
    cloud.entitlementsResult = Ok(cloudAi);
    await plans.load();
    await settle();
    expect(net.asked, unorderedEquals(['cabin', 'home']));
  });

  test('not while the cloud has not said', () async {
    await home();
    cloud.entitlementsResult = const Err(AppFailure(FailureKind.offline));
    await plans.load();
    await settle();
    expect(net.asked, isEmpty);
  });

  testWidgets('bought on the website: told when the app comes back', (
    tester,
  ) async {
    await tester.runAsync(() async {
      await home();
      cloud.entitlementsResult = Ok(cloudAi);
      final binding = TestWidgetsFlutterBinding.instance
        ..handleAppLifecycleStateChanged(AppLifecycleState.inactive)
        ..handleAppLifecycleStateChanged(AppLifecycleState.hidden)
        ..handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      final calls = cloud.entitlementCalls;
      binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await settle();
      expect(cloud.entitlementCalls, calls + 1);
      expect(net.asked, ['home']);
      // Again within the minute: the cloud isn't asked each time.
      binding
        ..handleAppLifecycleStateChanged(AppLifecycleState.inactive)
        ..handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await settle();
      expect(cloud.entitlementCalls, calls + 1);
    });
  });

  test('what a hub acts on, not when it renews', () {
    Entitlements read(Map<String, dynamic> more) => Entitlements.fromJson({
      ...plansFixture('entitlements_cloud_ai.json'),
      ...more,
    });
    final now = read(const {});
    expect(
      read(const {'expiresAt': '2030-01-01T00:00:00.000Z', 'state': 'grace'})
          .hubTerms,
      now.hubTerms,
    );
    expect(read(const {'state': 'hold'}).hubTerms, isNot(now.hubTerms));
    // A per-camera tier approved later (Ask to Buy) counts too.
    Map<String, dynamic> tier(String state) => {
      'recording': {
        'cameras': <Object>[],
        'subscription': {'product': 'recording.tier.129', 'state': state},
      },
    };
    expect(read(tier('active')).recordingTier, 'recording.tier.129');
    expect(read(tier('active')).hubTerms, isNot(now.hubTerms));
    expect(read(tier('expired')).hubTerms, now.hubTerms);
  });
}
