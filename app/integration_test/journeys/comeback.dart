import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:get_it/get_it.dart';

import 'journey.dart';
import 'walk.dart';

/// Signing in while setting up, and coming back on a new phone by signing in
/// (ADR 0126), for someone who isn't the home's owner.
final List<Journey> comebackJourneys = [
  const Journey('first-run-sign-in', _firstRun, area: 'First run'),
  const Journey(
    'member-new-phone',
    _memberNewPhone,
    area: 'Account',
    minutes: 5,
  ),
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

/// Someone of the home signs in on their phone, gets a new one, and is back
/// as what they were from the first run's sign-in; removed, they aren't.
Future<void> _memberNewPhone(Walk w) async {
  final hub = await w.world.startHub();
  final owner = await hub.pairOwner();
  await hub.addCamera(owner, await w.world.startCamera());
  w.step('the owner links the hub and invites someone');
  final theirs = await w.world.signIn(w.world.email());
  final ticket = await w.world.cloud.ok(
    'POST',
    '/v1/homes/link-tickets',
    token: theirs.token,
  );
  await hub.api.ok(
    'PUT',
    '/v1/hub/account',
    token: owner,
    body: {'ticket': ticket['ticket']},
  );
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
