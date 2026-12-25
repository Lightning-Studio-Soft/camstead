import 'dart:convert';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/cloud_ai/cloud_ai_routes.dart';
import 'package:camstead/features/plans/data/hub_plan_sync.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/features/plans/domain/plan_products.dart';

import 'package:flutter_test/flutter_test.dart' show find;
import 'package:get_it/get_it.dart';

import 'fakes.dart';
import 'journey.dart';
import 'setup.dart';
import 'walk.dart';

/// Accounts, plans and what they turn on.
final List<Journey> moneyJourneys = [
  const Journey('account-sign-in-out', _signInOut, area: 'Account'),
  const Journey('account-delete', _deleteAccount, area: 'Account'),
  const Journey('hub-link-unlink', _linkUnlink, area: 'Account'),
  const Journey('plus-buy-monthly', _buyPlus, area: 'Plans'),
  const Journey('plus-duplicate-delivery', _duplicate, area: 'Plans'),
  const Journey('plus-cancelled-sheet', _cancelled, area: 'Plans'),
  const Journey('plus-ask-to-buy', _askToBuy, area: 'Plans'),
  const Journey('plus-store-failed', _storeFailed, area: 'Plans'),
  const Journey('plus-other-account', _otherAccount, area: 'Plans'),
  const Journey('plus-signed-out', _buySignedOut, area: 'Plans'),
  const Journey('plus-expires', _expires, area: 'Plans'),
  const Journey('plans-each-bundle', _eachBundle, area: 'Plans'),
  const Journey(
    'recording-hub-not-linked',
    _recordNotLinked,
    area: 'Cloud recording',
  ),
  const Journey(
    'recording-per-camera',
    _recordPerCamera,
    area: 'Cloud recording',
  ),
  const Journey(
    'recording-paid-bundle',
    _bundleNotAskedAgain,
    area: 'Cloud recording',
  ),
  const Journey(
    'recording-bundle-clips',
    _bundleRecords,
    area: 'Cloud recording',
  ),
  const Journey(
    'recording-bundle-before-link',
    _bundleThenLink,
    area: 'Cloud recording',
  ),
  const Journey(
    'recording-bought-app-closed',
    _boughtAppClosed,
    area: 'Cloud recording',
  ),
  const Journey('ai-describe-and-ask', _cloudAi, area: 'Cloud AI', minutes: 6),
];

/// An owner's phone with a hub, a camera and an account, as after setup.
Future<String> _home(
  Walk w, {
  bool link = true,
  bool camera = true,
  int eventsEvery = 8,
}) async {
  final address = camera
      ? await w.world.startCamera(eventsEvery: eventsEvery)
      : null;
  final hub = await w.world.startHub();
  await w.launch();
  await w.pair(await hub.pairLink());
  await w.answerAway('camstead');
  if (address != null) await addCameraInApp(w, address);
  final email = w.world.email();
  await w.signIn(email);
  await w.go(AppRoutes.settings);
  if (link) await w.linkHub();
  return email;
}

/// A phone in demo mode, signed in: enough for the store's own journeys.
Future<String> _signedIn(Walk w, {bool freeMonth = false}) async {
  await w.launch(freeMonth: freeMonth);
  w.step('try the demo');
  await w.tap('welcome.demo');
  await w.see('cameras.list');
  final email = w.world.email();
  await w.signIn(email);
  await w.go(AppRoutes.settings);
  return email;
}

/// Plus, Monthly: its button, as a finger does.
Future<void> _tapMonthly(Walk w) async {
  w.step('buy Plus monthly');
  await w.open(AppRoutes.plus);
  await w.tapIn('plans.monthly');
}

Future<void> _signInOut(Walk w) async {
  await _signedIn(w);
  w.step('sign out');
  await w.open(AccountPaths.account);
  await w.tap('account.signOut');

  await w.see('account.email');
  w.step('the account row asks to sign in again');
  await w.go(AppRoutes.settings);
  await w.read('Sign in');
}

Future<void> _deleteAccount(Walk w) async {
  final email = await _signedIn(w);
  final before = await w.world.signIn(email);
  w.step('delete the account');
  await w.open(AccountPaths.account);
  await w.tap('account.delete');
  await w.tap('account.deleteConfirm');
  await w.see('account.email');
  w.step('the cloud forgot it');
  final again = await w.world.signIn(email);
  w.expectThat(
    'the same address is a new account',
    holds: again.id != before.id,
  );
}

Future<void> _linkUnlink(Walk w) async {
  final email = await _home(w, camera: false);
  w.step('the cloud lists the home');
  final account = await w.world.signIn(email);
  final hubId = await w.world.hub.id;
  Future<bool> listed() async => (await w.world.cloud.send(
    'GET',
    '/v1/me/homes',
    token: account.token,
  )).body.contains(hubId);
  await w.until('the home in the account', listed);
  w.step('unlink it');
  await w.open('/settings/hub');
  await w.tap('hub.account');
  await w.tap('hub.accountConfirm');
  await w.until('the home gone from the account', () async => !await listed());
}

Future<void> _buyPlus(Walk w) async {
  final email = await _signedIn(w, freeMonth: true);
  await _tapMonthly(w);
  await w.until('Plus', () => w.plans.state.shown.isPaid);
  w.step('thanks, once, and the transaction finished');
  w
    ..expectThat('one thank you', holds: _thanks(w) == 1)
    ..expectThat(
      'finished with the store',
      holds: w.store.finished.length == 1,
    );
  w.step('the cloud has it');
  final account = await w.world.signIn(email);
  final e = await w.world.entitlements(account.token);
  w
    ..expectThat('the cloud says plus: $e', holds: e['plan'] == 'plus')
    ..step('the page says so');
  await w.read('Plus');
  await w.read('Current');
}

int _thanks(Walk w) =>
    w.toasts.where((t) => t.text.startsWith('Thanks')).length;

Future<void> _duplicate(Walk w) async {
  await _signedIn(w);
  w.store.answers.add(StoreAnswer.okTwice);
  await _tapMonthly(w);
  await w.until('Plus', () => w.plans.state.shown.isPaid);
  await w.wait(const Duration(seconds: 3));
  w.expectThat(
    'thanked more than once: ${_thanks(w)} toasts, counted up to '
    '${w.mostRepeats}',
    holds: _thanks(w) == 1 && w.mostRepeats == 1,
  );
}

Future<void> _cancelled(Walk w) async {
  await _signedIn(w);
  w.store.answers.add(StoreAnswer.cancelled);
  await _tapMonthly(w);
  await w.wait(const Duration(seconds: 2));
  w
    ..expectThat('still free', holds: !w.plans.state.shown.isPaid)
    ..expectThat('no thanks for nothing', holds: _thanks(w) == 0)
    ..expectThat('the button works again', holds: w.plans.state.busy == null);
  w.step('and it can be bought after all');
  await w.tapIn('plans.monthly');
  await w.until('Plus', () => w.plans.state.shown.isPaid);
}

Future<void> _askToBuy(Walk w) async {
  await _signedIn(w);
  w.store.answers.add(StoreAnswer.pending);
  await _tapMonthly(w);
  await w.read('Waiting for the payment');
  w.expectThat('not Plus yet', holds: !w.plans.state.shown.isPaid);
  w.step('a parent approves it');
  w.store.approve();
  await w.until('Plus', () => w.plans.state.shown.isPaid);
  w.expectThat('no second thank you', holds: _thanks(w) <= 1);
}

Future<void> _storeFailed(Walk w) async {
  await _signedIn(w);
  w.store.answers.add(StoreAnswer.failed);
  await _tapMonthly(w);
  await w.until('a word about it', () => w.toasts.isNotEmpty);
  w
    ..expectThat('still free', holds: !w.plans.state.shown.isPaid)
    ..expectThat('the button works again', holds: w.plans.state.busy == null);
}

/// The Apple account already pays for Plus on another Camstead account.
Future<void> _otherAccount(Walk w) async {
  final other = await w.world.signIn(w.world.email('other'));
  final t = w.store.transaction(
    PlanProducts.plusMonthly,
    accountToken: other.id,
  );
  await w.world.cloud.ok(
    'POST',
    '/v1/purchases/apple',
    token: other.token,
    body: {'signedTransaction': t.verificationData.serverVerificationData},
  );
  await _signedIn(w);
  w.store.ownElsewhere(t);
  w.step('restore what the store holds');
  await w.open(AppRoutes.plus);
  await w.tap('plans.restore');
  await w.until('Plus here', () async {
    if (w.shows('plans.moveHere')) await w.tap('plans.moveHere');
    return w.plans.state.shown.isPaid;
  });
  w.step('the other account has it no more');
  final e = await w.world.entitlements(other.token);
  w.expectThat('moved, not copied: $e', holds: e['plan'] != 'plus');
}

/// Buying while signed out leads to signing in, then back to the plans.
Future<void> _buySignedOut(Walk w) async {
  await w.launch();
  await w.tap('welcome.demo');
  await w.see('cameras.list');
  await _tapMonthly(w);
  w.step('signed out: the way to sign in');
  w.expectThat('nothing asked of the store', holds: w.store.asked.isEmpty);
  if (w.shows('plans.signInToast')) {
    await w.tap('plans.signInToast');
  } else {
    await w.tap('plans.signIn');
  }
  await w.codeSignIn(w.world.email());
  w.step('back at the plans, it can be bought');
  await w.until('signed in', () => w.shows('account.signedIn'));
  await w.back();
  await w.tapIn('plans.monthly');
  await w.until('Plus', () => w.plans.state.shown.isPaid);
}

Future<void> _notify(Walk w, String event) => w.world.cloud.ok(
  'POST',
  '/_local/store/notify',
  body: {
    'store': 'apple',
    'originalTransactionId': w.store.owned.last.purchaseID,
    'event': event,
  },
);

Future<void> _expires(Walk w) async {
  await _signedIn(w);
  await _tapMonthly(w);
  await w.until('Plus', () => w.plans.state.shown.isPaid);
  w.step('cancelled in the store: Plus until its date');
  await _notify(w, 'cancel');
  await w.go(AppRoutes.settings);
  await w.open(AppRoutes.plus);
  await w.read("won't renew");
  w.step('payment failed: it says what to do');
  await _notify(w, 'grace');
  await w.go(AppRoutes.settings);
  await w.open(AppRoutes.plus);
  await w.read('Payment failed');
  w.step('ended: back to free, and it can be bought again');
  await _notify(w, 'expire');
  await w.go(AppRoutes.settings);
  await w.open(AppRoutes.plus);
  await w.read('Ended');
  w.expectThat('free again', holds: !w.plans.state.shown.isPaid);
  await w.tapIn('plans.monthly');
  await w.until('Plus again', () => w.plans.state.shown.isPaid);
}

/// Each bundle bought on its own account, monthly and yearly by turns.
Future<void> _eachBundle(Walk w) async {
  await _signedIn(w);
  for (final (tab, tier, yearly) in [
    ('unlimited30', CloudTier.unlimited30, false),
    ('unlimited180', CloudTier.unlimited180, true),
    ('ai', CloudTier.ai, false),
  ]) {
    w.step('buy $tab');
    await w.go(AppRoutes.settings);
    await w.open(AppRoutes.plus);
    await w.tap('plans.tab.$tab');
    await w.tap(yearly ? 'plans.price.yearly' : 'plans.price.monthly');
    await w.tap('plans.subscribe');
    await w.until(
      '$tab in the account',
      () => w.plans.state.shown.paidCloud?.tier == tier,
    );
    w.expectThat(
      'the store sold what was chosen: ${w.store.asked}',
      holds: w.store.asked.last == PlanProducts.bundle(tier, yearly: yearly),
    );
  }
}

/// Settings, Cloud recording, the first camera.
Future<String> _openCameraPlan(Walk w) async {
  final camera = (await w.sessions.active!.cameras()).valueOrNull!.first;
  await w.go(AppRoutes.settings);
  await w.tap('settings.cloudRecording');
  await _camerasListed(w, camera.id);
  await w.tap('cloudRecording.camera.${camera.id}');
  await w.see('cloudRecording.builder');
  return camera.id;
}

/// The whole way a person went: signed in, a hub never linked, a camera to
/// record. Wherever the app sends them, one tap at a time, it must end
/// with the camera recorded.
Future<void> _recordNotLinked(Walk w) async {
  final email = await _home(w, link: false);
  w.step('set up cloud recording for the camera');
  final camera = await _openCameraPlan(w);
  await w.tap('cloudRecording.save');
  final account = await w.world.signIn(email);
  // Once each: a tapped sheet still shows while it closes.
  final tapped = <String>{};
  await w.until('the camera recorded, or a way to get there', () async {
    // The "Link this hub?" sheet (HubLinkCubit) links on its one button.
    for (final k in [
      'hub.accountConfirm',
      'cloudRecording.link',
      'homes.hubLink.link',
    ]) {
      if (w.shows(k) && tapped.add(k)) await w.tap(k);
    }
    final toast = w.toasts.lastOrNull;
    final go = toast?.actionLabel;
    if (go != null && w.isTappable(go)) await w.tapText(go);
    return await _planned(w, account.token, camera);
  });
  // Just linked: the hub's first ask can be refused (401), which is never
  // "Not on this helper"; the hub asks again once the link is made.
  w.step('the camera in Cloud recording, just linked');
  await w.go(AppRoutes.settings);
  await w.tap('settings.cloudRecording');
  await w.until('the camera listed', () async {
    if (w.shows('cloudRecording.unavailable')) {
      throw StateError('Cloud recording says "Not on this helper"');
    }
    return w.shows('cloudRecording.camera.$camera');
  }, seconds: 30);
}

Future<bool> _planned(Walk w, String token, String cameraId) async {
  final r = await w.world.cloud.send('GET', '/v1/recording', token: token);
  return r.status == 200 && r.body.contains(cameraId);
}

Future<void> _recordPerCamera(Walk w) async {
  final email = await _home(w, eventsEvery: 25);
  w.step('a plan for one camera');
  final camera = await _openCameraPlan(w);
  await w.tap('cloudRecording.save');
  await w.until(
    'a tier bought',
    () => w.store.asked.any((id) => id.startsWith('recording.tier.')),
  );
  final account = await w.world.signIn(email);
  await w.until(
    'the plan in the cloud',
    () => _planned(w, account.token, camera),
  );
  w.step('the hub uploads its clips');
  await _clipsUploaded(w, camera);
  w.step('a clip plays back in the app');
  await w.go(AppRoutes.settings);
  await _openCameraPlan(w);
  await w.tap('cloudRecording.clips');
  await w.see('cloudClips.list', seconds: 40);
}

/// The hub's first ask of the cloud can come before the cloud knows it
/// (just linked, away just on): the list waits for a pull to refresh.
Future<void> _camerasListed(Walk w, String camera) =>
    w.until('the camera in Cloud recording', () async {
      if (w.shows('cloudRecording.camera.$camera')) return true;
      await w.pullToRefresh();
      return w.shows('cloudRecording.camera.$camera');
    }, seconds: 90);

/// The hub says it uploaded something for [camera].
Future<void> _clipsUploaded(Walk w, String camera) =>
    w.until('a clip in the cloud', () async {
      final hub = w.sessions.active!;
      final r = await hub.cloudRecording();
      final cams = r.valueOrNull?.cameras ?? const [];
      return cams.any(
        (c) => c.cameraId == camera && c.upload.lastUploadAt != null,
      );
    }, seconds: 120);

/// (b) Cloud AI records every camera: no price per camera any more.
Future<void> _bundleNotAskedAgain(Walk w) async {
  await _home(w);
  await _buyAi(w);
  w.step('look at the camera in Cloud recording');
  await w.go(AppRoutes.settings);
  await w.tap('settings.cloudRecording');
  final camera = (await w.sessions.active!.cameras()).valueOrNull!.first;
  // The camera's row, once the hub has the cloud's answer: then its page.
  await _camerasListed(w, camera.id);
  await w.tap('cloudRecording.camera.${camera.id}');
  await w.wait(const Duration(seconds: 2));
  final prices = w.words.where((t) => t.contains(RegExp(r'\$\d'))).toList();
  w.expectThat('asked to pay again: $prices', holds: prices.isEmpty);
}

Future<void> _buyAi(Walk w) async {
  w.step('buy Cloud AI');
  await w.open(AppRoutes.plus);
  await w.tap('plans.tab.ai');
  await w.tap('plans.subscribe');
  await w.until(
    'Cloud AI in the account',
    () => w.plans.state.shown.paidCloud?.tier == CloudTier.ai,
  );
}

/// The hub itself has [camera]'s plan, within seconds of getting one: no
/// page of the app open that would make it ask.
Future<void> _hubHasPlan(Walk w, String camera) =>
    w.until('the plan on the hub', () async {
      final r = await w.sessions.active!.cloudRecording();
      return r.valueOrNull?.camera(camera)?.state == CloudCameraState.active;
    }, seconds: 15);

/// Linked first, then bought: the hub had asked the cloud a moment before
/// the purchase, and was told to come back in 6 hours.
Future<void> _bundleRecords(Walk w) async {
  await _home(w, eventsEvery: 25);
  final camera = (await w.sessions.active!.cameras()).valueOrNull!.first;
  await w.until('the hub told there is no plan', () async {
    final r = (await w.sessions.active!.cloudRecording()).valueOrNull;
    return r != null && r.available && r.checkedAt != null;
  }, seconds: 90);
  await _buyAi(w);
  await _everyCameraRecorded(w, camera.id);
}

/// Bought first, then linked: Plans offers it once the plan is bought.
Future<void> _bundleThenLink(Walk w) async {
  await _home(w, link: false, eventsEvery: 25);
  final camera = (await w.sessions.active!.cameras()).valueOrNull!.first;
  await _buyAi(w);
  w.step('take the offer to link the hub');
  await w.tap('homes.hubLink.link');
  await w.until(
    'the hub linked',
    () async =>
        (await w.sessions.active!.accountLink()).valueOrNull?.linked ?? false,
  );
  await _everyCameraRecorded(w, camera.id);
}

/// Bought with no app open (on a computer, the website): nothing in the
/// app tells the hub; the cloud does, over the hub's rendezvous connection.
Future<void> _boughtAppClosed(Walk w) async {
  final email = await _home(w, eventsEvery: 25);
  final camera = (await w.sessions.active!.cameras()).valueOrNull!.first;
  await w.until('the hub told there is no plan', () async {
    final r = (await w.sessions.active!.cloudRecording()).valueOrNull;
    return r != null && r.available && r.checkedAt != null;
  }, seconds: 90);
  w.step('the app closed: it tells the hub nothing');
  await GetIt.I<HubPlanSync>().dispose();
  w.step('Cloud AI bought elsewhere');
  final account = await w.world.signIn(email);
  final original = 'journey-${account.id}';
  final tx = base64.encode(
    utf8.encode(
      jsonEncode({
        'productId': PlanProducts.aiMonthly,
        'transactionId': '$original-1',
        'originalTransactionId': original,
        'appAccountToken': account.id,
      }),
    ),
  );
  await w.world.cloud.ok(
    'POST',
    '/v1/purchases/apple',
    token: account.token,
    body: {'signedTransaction': 'fake:$tx'},
  );
  await _hubHasPlan(w, camera.id);
  await _clipsUploaded(w, camera.id);
}

Future<void> _everyCameraRecorded(Walk w, String cameraId) async {
  w.step('every camera is recorded, with nothing else to do');
  await _hubHasPlan(w, cameraId);
  await w.go(AppRoutes.settings);
  await w.tap('settings.cloudRecording');
  await _camerasListed(w, cameraId);
  await w.read('1 of 1 camera recorded');
  await _clipsUploaded(w, cameraId);
}

Future<void> _cloudAi(Walk w) async {
  await _home(w);
  w.step('without the plan: what it adds, and the way to it');
  await w.open(CloudAiPaths.settings);
  await w.tap('cloudAi.seePlans');
  w.expectThat('the plans', holds: w.location == AppRoutes.plus);
  await _buyAi(w);
  w.step('turn it on');
  await w.go(AppRoutes.settings);
  await w.tap('settings.cloudAi');
  await w.tap('cloudAi.switch');
  await w.tap('cloudAi.consent.turnOn');
  w.step('an event gets its description, in History');
  await w.go(AppRoutes.history);
  await w.until('a description', () async {
    if (find.textContaining('moves in front of').evaluate().isNotEmpty) {
      return true;
    }
    await w.pullToRefresh();
    return false;
  }, seconds: 120);
  w.step('ask about it');
  await w.open(CloudAiPaths.ask);
  await w.type('cloudAi.ask.field', 'Was there a car today?');
  await w.tap('cloudAi.ask.send');
  // Turns count from 1, oldest first (ask_screen.dart).
  await w.see('turn.1', seconds: 40);
}
