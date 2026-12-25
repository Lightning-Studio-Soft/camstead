import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/homes/data/hub_account_sync.dart';
import 'package:clock/clock.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/fakes.dart';
import '../account/account_fakes.dart';
import 'homes_fakes.dart';

PairedHub _paired(String id, {HubRole role = HubRole.member}) => PairedHub(
  id: id,
  name: 'Home',
  addresses: const [],
  fingerprint: fakeB64,
  publicKey: fakeB64,
  deviceId: 'd1',
  role: role,
  pairedAt: testNow,
);

/// What each hub knows and was asked; it outlives the connections to it.
class _Home {
  bool linked = true;
  bool down = false;
  bool old = false;
  String? account;
  final asked = <String>[];
}

class _Hub extends FakeHubRepository {
  _Hub(this.id, this.home, this.cloudAccount, {required super.role})
    : super(clock: testClock, bundle: DiskBundle());

  final String id;
  final _Home home;

  /// Whose ticket the cloud made: the signed-in account's.
  final String? Function() cloudAccount;
  final _link = StreamController<HubUpdate>.broadcast();

  @override
  String get hubId => id;

  @override
  Stream<HubUpdate> get updates => _link.stream;

  Result<MyAccount> get _answer =>
      Ok(MyAccount(linked: home.linked, accountId: home.account));

  @override
  Future<Result<MyAccount>> myAccount() async {
    if (home.down) return const Err(AppFailure(FailureKind.offline));
    if (home.old) return const Err(AppFailure(FailureKind.notFound));
    home.asked.add('get');
    return _answer;
  }

  @override
  Future<Result<MyAccount>> giveMyAccount(String ticket) async {
    home.asked.add('give');
    home.account = cloudAccount();
    return _answer;
  }

  void online() => _link.add(const LinkChanged(HubLink.online));
}

Account _other() => Account(
  id: 'someone-else',
  email: 'alex@example.com',
  providers: const [],
  createdAt: testNow,
);

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  late AppDatabase db;
  late HubSessions sessions;
  late SeededAccount account;
  late FakeHomesRepository cloud;
  late HubAccountSync sync;
  late Map<String, _Home> at;
  late List<_Hub> opened;
  late DateTime now;

  Future<void> settle() async {
    for (var i = 0; i < 20; i++) {
      await Future<void>.delayed(Duration.zero);
    }
  }

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    db = AppDatabase.memory();
    at = {};
    opened = [];
    now = testNow;
    account = SeededAccount(AccountState(loaded: true, account: sam));
    cloud = FakeHomesRepository();
    sessions = HubSessions(
      store: HubStore(dao: db.hubsDao, secrets: MemorySecretStore()),
      prefs: await LocalPrefs.open(),
      open:
          (
            hub,
            token, {
            required onAddressChanged,
            required onUnauthorized,
            required onReachChanged,
          }) {
            final h = _Hub(
              hub.id,
              at.putIfAbsent(hub.id, _Home.new),
              () => account.state.account?.id,
              role: hub.role,
            );
            opened.add(h);
            return h;
          },
      openDemo: fakeHub,
    );
    sync = HubAccountSync(
      sessions: sessions,
      account: account,
      homes: cloud,
      clock: Clock(() => now),
    );
  });
  tearDown(() async {
    await sync.dispose();
    await account.close();
    sessions.dispose();
    await db.close();
  });

  Future<_Home> home({bool linked = true}) async {
    at['home'] = _Home()..linked = linked;
    await sessions.addPaired(_paired('home'), 'token');
    return at['home']!;
  }

  test('signed in and paired: the hub hears whose phone it is, once', () async {
    final h = await home();
    sync.start();
    await settle();
    expect(h.account, sam.id);
    expect(h.asked, ['get', 'give']);
    expect(cloud.calls, ['memberTicket home'], reason: 'for that hub only');
    opened.last.online();
    await settle();
    expect(h.asked, ['get', 'give'], reason: 'nothing left to say');
  });

  test('every paired hub, whatever this phone is there', () async {
    for (final r in HubRole.values) {
      await sessions.addPaired(_paired(r.name, role: r), 'token');
    }
    sync.start();
    await settle();
    expect(at.values.map((h) => h.account), everyElement(sam.id));
  });

  test('signed out: nothing is said, then signing in says it', () async {
    account.push(const AccountState(loaded: true));
    final h = await home();
    sync.start();
    await settle();
    expect(h.asked, isEmpty);
    account.push(AccountState(loaded: true, account: sam));
    await settle();
    expect(h.account, sam.id);
  });

  test('another account signs in on this phone: the hub hears that', () async {
    final h = await home();
    sync.start();
    await settle();
    account.push(AccountState(loaded: true, account: _other()));
    await settle();
    expect(h.account, 'someone-else');
  });

  test('a hub nobody linked takes no account; asked again later', () async {
    final h = await home(linked: false);
    sync.start();
    await settle();
    expect(h.asked, ['get']);
    expect(cloud.calls, isEmpty);
    h.linked = true;
    opened.last.online();
    await settle();
    expect(h.asked, ['get'], reason: 'not at every connection');
    now = now.add(HubAccountSync.recheck);
    opened.last.online();
    await settle();
    expect(h.account, sam.id);
  });

  test('a hub that was away hears it when it is back', () async {
    final h = await home();
    h.down = true;
    sync.start();
    await settle();
    expect(h.account, isNull);
    h.down = false;
    now = now.add(HubAccountSync.retry);
    opened.last.online();
    await settle();
    expect(h.account, sam.id);
  });

  test('the cloud away: tried again, and an older hub is left alone', () async {
    final h = await home();
    cloud.ticket = const Err(AppFailure(FailureKind.offline));
    sync.start();
    await settle();
    expect(h.asked, ['get']);
    cloud.ticket = FakeHomesRepository().ticket;
    now = now.add(HubAccountSync.retry);
    opened.last.online();
    await settle();
    expect(h.account, sam.id);

    at['cabin'] = _Home()..old = true;
    cloud.calls.clear();
    await sessions.addPaired(_paired('cabin'), 'token');
    await settle();
    expect(at['cabin']!.asked, isEmpty);
    expect(cloud.calls, isEmpty);
  });
}
