import 'package:camstead/core/legal/terms.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:camstead/features/sharing/sharing_paths.dart';
import 'package:flutter/widgets.dart' show Key;
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';

import 'journey.dart';
import 'setup.dart';
import 'walk.dart';

/// The terms (contracts/accounts.md "Accepting the terms"): the line over
/// the sign-in buttons, "Before you start", and "We've updated our terms".
final List<Journey> termsJourneys = [
  const Journey('account-terms-sign-in', _signIn, area: 'Account'),
  const Journey('terms-gate', _gate, area: 'Account', minutes: 6),
];

String? get _deviceTerms =>
    GetIt.I<LocalPrefs>().getString(LocalPrefs.kTermsVersion);

/// Settings, Account: the line right above the buttons, its two pages, an
/// email code; the cloud has the account's agreement.
Future<void> _signIn(Walk w) async {
  await ownerHome(w);
  w.step('the terms line over the sign-in buttons');
  await w.open(AccountPaths.account);
  await w.see('terms.line');
  final line = w.tester.getRect(find.byKey(const Key('terms.line')));
  final first = w.tester.getRect(find.byKey(const Key('account.email')));
  w
    ..expectThat(
      'the line is above the buttons',
      holds: line.bottom <= first.top,
    )
    ..expectThat(
      'it names the button',
      holds: w.words.any(
        (s) => s.startsWith('By tapping Continue, you agree to the Terms'),
      ),
    );
  w.step('both pages open');
  await w.tester.tapOnText(find.textRange.ofSubstring('Terms of Service'));
  await w.tester.tapOnText(find.textRange.ofSubstring('Privacy Policy'));
  await w.wait(const Duration(milliseconds: 300));
  w.expectThat(
    'the terms and the privacy policy',
    holds:
        w.pages.contains(SiteLinks.terms) &&
        w.pages.contains(SiteLinks.privacy),
  );
  w.step('sign in under the line');
  await w.codeSignIn(w.world.email());
  await w.see('account.signedIn');
  w.step('the cloud recorded the agreement');
  await w.until('the account accepted this version', () async {
    final me = await GetIt.I<AccountRepository>().refreshAccount();
    final terms = me.valueOrNull?.terms;
    return terms?.accepted == kTermsVersion && terms?.acceptedAt != null;
  });
  w.expectThat('kept on the device too', holds: _deviceTerms == kTermsVersion);
}

/// No agreement on the device: pairing asks first ("Before you start");
/// Not now leaves it unpaired. Then the terms change: "We've updated our
/// terms" at home, live view keeps working without it, and sharing (an
/// account action) waits for it.
Future<void> _gate(Walk w) async {
  final hub = await w.world.startHub();
  final address = await w.world.startCamera();
  await w.launch(terms: null);
  w.step('pairing asks for the terms first');
  await w.go(AppRoutes.pair);
  await w.until('Pair', () => w.shows('pair.paste') || w.shows('pair.link'));
  if (!w.shows('pair.link')) await w.tap('pair.paste');
  await w.type('pair.link', await hub.pairLink());
  await w.wait(const Duration(milliseconds: 600));
  await w.tap('pair.submit');
  await w.see('terms.sheet');
  await w.read('Before you start');
  await w.tap('terms.later');
  await w.wait(const Duration(seconds: 1));
  w.expectThat(
    'not now: not paired, nothing kept',
    holds:
        !w.shows('terms.sheet') &&
        w.sessions.activeHub == null &&
        _deviceTerms == null,
  );
  await w.tap('pair.submit');
  await w.tap('terms.agree');
  await w.see('pair.open', seconds: 40);
  w.expectThat('agreed on the device', holds: _deviceTerms == kTermsVersion);
  await w.tap('pair.open');
  await w.answerAway('off');
  await addCameraInApp(w, address);
  final cameraId = (await w.sessions.active!.cameras()).valueOrNull!.first.id;

  w.step('the terms changed: asked at home, once');
  await w.launch(terms: '2026-01-01');
  await w.until('the cameras', () => w.location == AppRoutes.cameras);
  await w.see('terms.sheet', seconds: 30);
  await w.read("We've updated our terms");
  await w.tap('terms.later');

  w.step('live view keeps working without it');
  await w.open(AppRoutes.camera(cameraId));
  await w.read('LIVE', seconds: 40);
  w.expectThat('no sheet over live view', holds: !w.shows('terms.sheet'));
  await w.back();
  await w.wait(const Duration(seconds: 1));
  w.expectThat('not asked again this run', holds: !w.shows('terms.sheet'));

  w.step('sharing waits for the terms');
  await w.open(SharingPaths.invite);
  await w.tap('invite.create');
  await w.see('terms.sheet');
  await w.tap('terms.agree');
  await w.see('invite.qr', seconds: 30);
  w.expectThat('agreed on the device', holds: _deviceTerms == kTermsVersion);
}
