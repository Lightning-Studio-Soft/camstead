import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/router/routes.dart';

import 'package:flutter_test/flutter_test.dart' show find;

import 'journey.dart';
import 'walk.dart';
import 'world.dart';

/// First run, the hub, the cameras, alerts and people.
final List<Journey> setupJourneys = [
  const Journey('setup-first-run', _firstRun, area: 'First run'),
  const Journey('camera-zero-serial-two-homes', _zeroSerial, area: 'Cameras'),
  const Journey('demo-in-out', _demo, area: 'First run'),
  const Journey('setup-guide-reopens', _guideReopens, area: 'First run'),
  const Journey('home-away-switch', _homeAway, area: 'Home and Away'),
  const Journey('guest-invited-removed', _guest, area: 'Sharing'),
  const Journey('hub-offline-back', _hubOffline, area: 'Hub'),
  const Journey('setup-guide-all-done', _guideAllDone, area: 'First run'),
];

/// Adds the camera at [address] in the app: Add camera, its address, login.
Future<void> addCameraInApp(Walk w, String address) async {
  w.step('add the camera by its address');
  await w.go(AppRoutes.cameras);
  await w.open(AppRoutes.addCamera);
  await w.type('add.address', address);
  await w.tap('add.useAddress');
  await w.until(
    'the camera asked for its password',
    () => w.shows('add.password') || w.shows('add.done'),
    seconds: 60,
  );
  if (w.shows('add.password')) {
    await w.type('add.username', World.cameraUser);
    await w.type('add.password', World.cameraPassword);
    await w.tap('add.submit');
  }
  await w.see('add.done', seconds: 60);
  await w.tap('add.done');
}

/// Welcome, pair, a camera, live view, an event, its clip.
Future<void> _firstRun(Walk w) async {
  final address = await w.world.startCamera();
  final hub = await w.world.startHub();
  await w.launch();
  w.expectThat(
    'Welcome is first',
    holds: w.location == AppRoutes.welcome && w.shows('welcome.pair'),
  );
  await w.pair(await hub.pairLink());
  await w.answerAway('off');
  w.expectThat(
    'the first phone is the owner',
    holds: w.sessions.activeHub?.role == HubRole.owner,
  );
  await addCameraInApp(w, address);

  w.step('watch it live');
  await w.go(AppRoutes.cameras);
  final cameras = (await w.sessions.active!.cameras()).valueOrNull!;
  w.expectThat('one camera on the hub', holds: cameras.length == 1);
  await w.open(AppRoutes.camera(cameras.first.id));
  await w.read('LIVE', seconds: 40);
  await w.back();

  w.step('its event is in History');
  await w.go(AppRoutes.history);
  await w.read(RegExp('saw a car|crossed'), seconds: 40);
}

/// Settings, Setup guide, on a home where every step is done.
Future<void> _guideAllDone(Walk w) async {
  final address = await w.world.startCamera();
  final hub = await w.world.startHub();
  await w.launch();
  await w.pair(await hub.pairLink());
  await w.answerAway('camstead');
  await addCameraInApp(w, address);
  w.step('finish every step of the guide');
  await w.go(AppRoutes.cameras);
  await w.see('guide.card');
  await w.tap('guide.step.alerts');
  await w.tap('alerts.turnOn');
  await w.until('alerts allowed', () => w.permission.asked > 0);
  if (w.shows('alerts.close')) await w.tap('alerts.close');
  await w.sessions.active!.setMode(HubMode.away);
  await w.until('the guide done and gone', () => !w.shows('guide.card'));
  w.step('ask for it again');
  final before = w.toasts.length;
  await w.go(AppRoutes.settings);
  await w.tap('settings.setupGuide');
  await w.wait(const Duration(seconds: 3));
  w.expectThat(
    'Setup guide showed nothing',
    holds: w.shows('guide.card') || w.toasts.length > before,
  );
}

/// Settings, Setup guide, with a step still to do and the card hidden.
Future<void> _guideReopens(Walk w) async {
  final hub = await w.world.startHub();
  await w.launch();
  await w.pair(await hub.pairLink());
  await w.answerAway('off');
  await addCameraInApp(w, await w.world.startCamera());
  await w.go(AppRoutes.cameras);
  w.step('hide the guide');
  await w.tap('guide.menu');
  await w.tap('guide.dismiss');
  await w.until('it gone', () => !w.shows('guide.card'));
  w.step('Settings brings it back');
  await w.go(AppRoutes.settings);
  await w.tap('settings.setupGuide');
  await w.see('guide.card');
}

/// Home and Away from the Cameras page, kept by the hub.
Future<void> _homeAway(Walk w) async {
  await ownerHome(w);
  Future<HubMode?> mode() async =>
      (await w.sessions.active!.mode()).valueOrNull?.mode;
  for (final m in [HubMode.away, HubMode.home]) {
    w.step('switch to ${m.name}');
    await w.go(AppRoutes.cameras);
    await w.tap('mode.${m.name}');
    await w.until('the hub in ${m.name}', () async => await mode() == m);
  }
}

/// A guest sees the camera, not the settings, and is out when removed.
Future<void> _guest(Walk w) async {
  final hub = await w.world.startHub();
  final owner = await hub.pairOwner();
  await hub.addCamera(owner, await w.world.startCamera());
  w.step('the owner invites a guest for a day');
  final invite = await hub.api.ok(
    'POST',
    '/v1/invites',
    token: owner,
    body: {
      'role': 'guest',
      'scope': {'all': true, 'groups': <String>[], 'cameras': <String>[]},
      'guest': {
        'until': DateTime.now()
            .toUtc()
            .add(const Duration(days: 1))
            .toIso8601String(),
      },
    },
  );
  await w.launch();
  await w.pair(invite['uri'] as String);
  await w.until('the cameras', () => w.location == AppRoutes.cameras);
  await w.read('Porch');
  w
    ..expectThat('a guest', holds: w.sessions.active?.role == HubRole.guest)
    ..expectThat('no Add', holds: !w.shows('cameras.add'));
  await w.go(AppRoutes.settings);
  w.expectThat(
    'no plans or storage for a guest',
    holds: !w.shows('settings.cloudRecording') && !w.shows('settings.storage'),
  );
  w.step('the owner removes them');
  final devices = await hub.api.ok('GET', '/v1/devices', token: owner);
  final guest = ((devices['devices'] ?? devices['items']) as List)
      .cast<Map<String, dynamic>>()
      .firstWhere((d) => d['role'] == 'guest');
  await hub.api.ok('DELETE', '/v1/devices/${guest['id']}', token: owner);
  await w.see('welcome.pair', seconds: 60);
}

/// The hub's plug pulled, and put back.
Future<void> _hubOffline(Walk w) async {
  await ownerHome(w);
  w.step('pull the plug');
  await w.world.hub.stop();
  await w.go(AppRoutes.cameras);
  await w.read(RegExp("[Oo]ffline|[Cc]an't reach|[Nn]ot reach"), seconds: 60);
  w.step('put it back');
  await w.world.hub.start();
  await w.until(
    'the hub back by itself',
    () async => (await w.sessions.active!.cameras()).isOk,
    seconds: 60,
  );
  await w.until(
    'the app says nothing is wrong',
    () => find.textContaining(RegExp('[Oo]ffline')).evaluate().isEmpty,
    seconds: 60,
  );
}

/// The demo, and the way out of it.
Future<void> _demo(Walk w) async {
  await w.launch();
  await w.tap('welcome.demo');
  await w.see('cameras.list');
  await w.go(AppRoutes.settings);
  await w.tap('settings.leaveDemo');
  await w.see('welcome.pair');
}

/// This phone as the owner of a new hub with one camera, set up outside the
/// app where the journey isn't about that.
Future<String> ownerHome(Walk w) async {
  final hub = await w.world.startHub();
  final address = await w.world.startCamera();
  await w.launch();
  await w.pair(await hub.pairLink());
  await w.answerAway('off');
  await addCameraInApp(w, address);
  return (await w.sessions.active!.cameras()).valueOrNull!.first.id;
}

/// Two homes, two accounts, two cameras that both answer serial "0" (cheap
/// cameras do): each home adds its own.
Future<void> _zeroSerial(Walk w) async {
  w.step('another home claims its own "0" camera');
  final other = await w.world.startHub(name: 'other');
  final owner = await other.pairOwner();
  final them = await w.world.signIn(w.world.email('other'));
  final ticket = await w.world.cloud.ok(
    'POST',
    '/v1/homes/link-tickets',
    token: them.token,
  );
  await other.api.ok(
    'PUT',
    '/v1/hub/account',
    token: owner,
    body: {'ticket': ticket['ticket']},
  );
  await other.addCamera(owner, await w.world.startCamera(serial: '0'));
  w.step('this home adds its own');
  final hub = await w.world.startHub();
  await w.launch();
  await w.pair(await hub.pairLink());
  await w.answerAway('off');
  await w.signIn(w.world.email());
  await w.linkHub();
  await addCameraInApp(w, await w.world.startCamera(serial: '0'));
}
