import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:clock/clock.dart';
import 'package:get_it/get_it.dart';

import 'journey.dart';
import 'walk.dart';
import 'world.dart';

/// Signing in while setting up, and coming back on a new phone by signing in
/// (ADR 0126), for someone who isn't the home's owner; and asking to join
/// when the hub never heard of their account (ADR 0127), from both sides.
final List<Journey> comebackJourneys = [
  const Journey('first-run-sign-in', _firstRun, area: 'First run'),
  const Journey(
    'member-new-phone',
    _memberNewPhone,
    area: 'Account',
    minutes: 5,
  ),
  const Journey('backup-owner', _backupOwner, area: 'Account'),
  const Journey('backup-asks', _backupAsks, area: 'Account'),
  const Journey('ask-to-join', _askToJoin, area: 'Account'),
  const Journey('owner-lets-in', _ownerLetsIn, area: 'Account'),
];

/// A phone nobody set up: no hub, no account, another identity.
Future<void> _newPhone(Walk w) async {
  w.step('a new phone');
  await GetIt.I<AccountRepository>().signOut();
  await w.sessions.forgetAll();
  await GetIt.I<SecretStore>().delete(DeviceIdentity.seedKey);
  await w.launch(offerSignIn: true);
  await w.see('welcome.start');
}

/// A new iPhone set up from the old one's backup: the app's list of homes
/// came along, its keys and the account's session (the Keychain) didn't.
Future<void> _fromBackup(Walk w, TestHub hub) async {
  w.step('a new iPhone, from a backup');
  final secrets = GetIt.I<SecretStore>();
  await GetIt.I<AccountRepository>().signOut();
  await secrets.delete(HubStore.tokenKey(await hub.id));
  await secrets.delete(DeviceIdentity.seedKey);
  await w.launch();
  await w.see('welcome.start');
}

/// The owner on that phone: signing in lists their home to rejoin, never as
/// here already with no way on (2026-12-28).
Future<void> _backupOwner(Walk w) async {
  final hub = await w.world.startHub();
  await w.launch();
  await w.pair(await hub.pairLink());
  await w.answerAway('off');
  final email = w.world.email();
  await w.signIn(email);
  await w.linkHub();

  await _fromBackup(w, hub);
  w.step('sign in, rejoin');
  await w.tap('welcome.restore');
  await w.codeSignIn(email);
  await w.see('homes.home.${await hub.id}', seconds: 30);
  await w.shot('homes');
  await w.tap('homes.rejoin.${await hub.id}');
  await w.until('the cameras', () => w.location == AppRoutes.cameras);
  w.expectThat(
    'the owner again',
    holds: w.sessions.activeHub?.role == HubRole.owner,
  );

  w.step('opened again: still in');
  await w.launch();
  await w.until('the cameras', () => w.location == AppRoutes.cameras);
}

/// Someone who never signed in, on that phone: the hub doesn't know their
/// account, and the home it had is found on this Wi-Fi to ask its owner.
Future<void> _backupAsks(Walk w) async {
  final hub = await w.world.startHub();
  final owner = await hub.pairOwner();
  await _link(w, hub, owner);
  final invite = await hub.api.ok(
    'POST',
    '/v1/invites',
    token: owner,
    body: {'role': 'member'},
  );
  await w.launch();
  await w.pair(invite['uri'] as String);
  await w.until('the cameras', () => w.location == AppRoutes.cameras);

  w.atHome(hub);
  await _fromBackup(w, hub);
  w.step('sign in, ask the owner');
  await w.tap('welcome.restore');
  await w.codeSignIn(w.world.email('member'));
  await w.tap('askHome.ask.${await hub.id}');
  await w.see('askHome.waiting');
}

/// Asked once on the way in, after pairing; Not now goes on. An owner who
/// signs in there is offered the hub's link in the same go.
Future<void> _firstRun(Walk w) async {
  final hub = await w.world.startHub();
  await w.launch(offerSignIn: true);
  await w.pair(await hub.pairLink());
  await w.read('Want to sign in?');
  await w.tap('firstSignIn.notNow');
  await w.answerAway('off');

  await hub.stop();
  final other = await w.world.startHub(name: 'other');
  await _newPhone(w);
  await w.pair(await other.pairLink());
  await w.read('Want to sign in?');
  await w.codeSignIn(w.world.email());
  w.step('the hub is linked on the way');
  await w.see('homes.hubLink.link', seconds: 30);
  await w.tap('homes.hubLink.link');
  await w.answerAway('off');
  w.expectThat(
    'the hub is the account’s',
    holds: (await w.sessions.active!.accountLink()).valueOrNull!.linked,
  );
}

/// The owner's phone links [hub] to their account. The account's token.
Future<String> _link(Walk w, TestHub hub, String owner) async {
  final account = await w.world.signIn(w.world.email());
  final ticket = await w.world.cloud.ok(
    'POST',
    '/v1/homes/link-tickets',
    token: account.token,
  );
  await hub.api.ok(
    'PUT',
    '/v1/hub/account',
    token: owner,
    body: {'ticket': ticket['ticket']},
  );
  return account.token;
}

const _requests = '/v1/me/join-requests';

/// Someone of the home whose old phone never told the hub who they are: on
/// the new one, signing in lists nothing. At home it finds the hub, asks,
/// and is in by itself once the owner says yes.
Future<void> _askToJoin(Walk w) async {
  final hub = await w.world.startHub();
  final owner = await hub.pairOwner();
  await hub.addCamera(owner, await w.world.startCamera());
  final theirs = await _link(w, hub, owner);
  final id = await hub.id;

  await w.launch();
  w.step('away from home: nothing to ask');
  await w.tap('welcome.restore');
  final email = w.world.email('member');
  await w.codeSignIn(email);
  await w.see('askHome.nothing', seconds: 40);

  w
    ..step('at home: it finds the hub and asks its owner')
    ..atHome(hub);
  await w.launch();
  // Signed in still: the same button opens the page.
  await w.tap('welcome.restore');
  await w.tap('askHome.ask.$id');
  await w.see('askHome.waiting');
  await w.shot('waiting');

  w.step('the app is closed and opened again: it still waits');
  await w.launch();
  await w.tap('welcome.restore');
  await w.see('askHome.waiting');

  w.step('the owner says yes');
  final list = await w.world.cloud.ok(
    'GET',
    '$_requests?homes=1',
    token: theirs,
  );
  final asked = (list['incoming'] as List).single as Map<String, dynamic>;
  w.expectThat('it is for this home', holds: asked['hubId'] == id);
  final invite = await hub.api.ok(
    'POST',
    '/v1/invites',
    token: owner,
    body: {'role': 'member'},
  );
  await w.world.cloud.ok(
    'POST',
    '$_requests/${asked['id']}/invite',
    token: theirs,
    body: {
      'invite': await PushCipher.sealInvite(
        invite['uri'] as String,
        asked['id'] as String,
        asked['publicKey'] as String,
      ),
    },
  );
  await w.until(
    'the cameras',
    () => w.location == AppRoutes.cameras,
    seconds: 40,
  );
  w.expectThat(
    'as what the owner chose',
    holds: w.sessions.activeHub?.role == HubRole.member,
  );
  await w.read('Porch');
  await w.until(
    'the hub knows whose phone it is now: next time signing in is enough',
    () async =>
        (await w.sessions.active!.myAccount()).valueOrNull?.accountId != null,
  );
  final them = await w.world.signIn(email);
  await w.until('no request is left behind', () async {
    final mine = await w.world.cloud.ok(
      'GET',
      '$_requests?homes=1',
      token: them.token,
    );
    return (mine['outgoing'] as List).isEmpty;
  });
}

/// The other side: the owner reads who asks, and lets them in with an
/// invite's choices. What their phone gets opens the hub, as that.
Future<void> _ownerLetsIn(Walk w) async {
  final hub = await w.world.startHub();
  await w.launch();
  await w.pair(await hub.pairLink());
  await w.answerAway('off');
  await w.signIn(w.world.email());
  await w.linkHub();

  w.step('someone asks from their phone');
  final them = await w.world.signIn(w.world.email('sam'));
  final phone = PushCipher(MemorySecretStore(), clock: const Clock());
  final asked = await w.world.cloud.ok(
    'POST',
    _requests,
    token: them.token,
    body: {
      'hubId': await hub.id,
      'publicKey': await phone.publicKey(),
      'deviceName': "Sam's phone",
    },
  );
  final id = asked['id'] as String;

  w.step('the owner approves in Settings, Account, Requests');
  await w.open(AccountPaths.account);
  await w.tap('account.requests');
  await w.read("Sam's phone");
  await w.tap('requests.in.$id');
  await w.see('pairRequests.sheet');
  await w.shot('approve');
  await w.tap('pairRequests.approve');
  await w.read('Approved');

  w.step('their phone opens the invite and pairs with it');
  final mine = await w.world.cloud.ok(
    'GET',
    '$_requests?homes=1',
    token: them.token,
  );
  final sealed = ((mine['outgoing'] as List).single as Map)['invite'];
  final uri = await phone.openInvite(sealed as String, id);
  w.expectThat('only their phone opens it', holds: uri != null);
  final paired = await hub.api.ok(
    'POST',
    '/v1/pair',
    body: {
      'code': Uri.parse(uri!).queryParameters['c'],
      'deviceName': "Sam's phone",
      'platform': 'ios',
      'publicKey': DeviceIdentity.b64(List.filled(32, 7)),
    },
  );
  w.expectThat('as a viewer', holds: paired['role'] == 'viewer');
}

/// Someone of the home signs in on their phone, gets a new one, and is back
/// as what they were from the first run's sign-in; removed, they aren't.
Future<void> _memberNewPhone(Walk w) async {
  final hub = await w.world.startHub();
  final owner = await hub.pairOwner();
  await hub.addCamera(owner, await w.world.startCamera());
  w.step('the owner links the hub and invites someone');
  await _link(w, hub, owner);
  final invite = await hub.api.ok(
    'POST',
    '/v1/invites',
    token: owner,
    body: {'role': 'member'},
  );

  await w.launch(offerSignIn: true);
  await w.pair(invite['uri'] as String);
  final email = w.world.email('member');
  w.step('they sign in when asked');
  await w.codeSignIn(email);
  await w.until('the cameras', () => w.location == AppRoutes.cameras);
  await w.until(
    'the hub knows whose phone it is, by itself',
    () async =>
        (await w.sessions.active!.myAccount()).valueOrNull?.accountId != null,
  );

  await _newPhone(w);
  w.step('Get started, sign in, rejoin');
  await w.tap('welcome.start');
  await w.codeSignIn(email);
  final id = await hub.id;
  await w.tap('homes.rejoin.$id');
  await w.until('the cameras', () => w.location == AppRoutes.cameras);
  w.expectThat(
    'a member again, never the owner',
    holds: w.sessions.activeHub?.role == HubRole.member,
  );
  await w.read('Porch');

  w.step('removed: signing in finds nothing');
  final devices = await hub.api.ok('GET', '/v1/devices', token: owner);
  for (final d
      in ((devices['devices'] ?? devices['items']) as List)
          .cast<Map<String, dynamic>>()
          .where((d) => d['role'] == 'member')) {
    await hub.api.ok('DELETE', '/v1/devices/${d['id']}', token: owner);
  }
  final them = await w.world.signIn(email);
  await w.until('the cloud forgot them', () async {
    final homes = await w.world.cloud.ok(
      'GET',
      '/v1/me/homes',
      token: them.token,
    );
    return (homes['homes'] as List).isEmpty;
  });
}
