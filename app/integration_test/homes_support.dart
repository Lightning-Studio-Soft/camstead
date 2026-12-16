import 'dart:async';

import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

import 'support.dart';

/// What the homes journeys (restore, claims) take from `--dart-define`s:
/// a local cloud (`CLOUD_URL`, reachable from the phone), an account whose
/// address ends in `@e2e.camstead.test` (`ACCOUNT_EMAIL`) with the cloud's
/// fixed code (`E2E_EMAIL_CODE`), a hub's link (`PAIR_URI`) and a camera.
abstract final class HomesQa {
  static const cloud = String.fromEnvironment('CLOUD_URL');
  static const email = String.fromEnvironment('ACCOUNT_EMAIL');
  static const code = String.fromEnvironment('E2E_EMAIL_CODE');
  static const pairUri = String.fromEnvironment('PAIR_URI');
  static const cameraHost = String.fromEnvironment('CAMERA_HOST');
  static const cameraBrand = String.fromEnvironment('CAMERA_BRAND');
  static const cameraUser = String.fromEnvironment(
    'CAMERA_USER',
    defaultValue: 'admin',
  );
  static const cameraPass = String.fromEnvironment('CAMERA_PASS');
  static const cameraMainUrl = String.fromEnvironment('CAMERA_MAIN_URL');
  static const cameraName = String.fromEnvironment(
    'CAMERA_NAME',
    defaultValue: 'Front Door',
  );

  static void check({bool pair = true}) {
    expect(cloud, isNotEmpty, reason: 'CLOUD_URL');
    expect(email, endsWith('@e2e.camstead.test'), reason: 'ACCOUNT_EMAIL');
    expect(code, hasLength(6), reason: 'E2E_EMAIL_CODE');
    if (pair) {
      expect(pairUri, startsWith('camstead://pair?'), reason: 'PAIR_URI');
    }
  }
}

void result(String line) => debugPrint('CAMSTEAD_RESULT $line');

/// Pairs with [HomesQa.pairUri] (pasted, as a person would) and opens the
/// hub.
Future<void> pairWithLink(WidgetTester tester) async {
  final sessions = GetIt.I<HubSessions>();
  final router = GetIt.I<GoRouter>();
  if (sessions.isDemo) await sessions.leaveDemo();
  router.go(AppRoutes.pair);
  await waitFor(tester, find.byKey(const Key('pair.paste')));
  await tester.tap(find.byKey(const Key('pair.paste')));
  await waitFor(tester, find.byKey(const Key('pair.link')));
  await tester.enterText(find.byKey(const Key('pair.link')), HomesQa.pairUri);
  await tester.tap(find.byKey(const Key('pair.submit')));
  await waitFor(
    tester,
    find.byKey(const Key('pair.open')),
    timeout: const Duration(seconds: 30),
  );
  result('paired as ${sessions.activeHub?.role.name}');
}

/// Signs in with [HomesQa.email] and the fixed code, from wherever an
/// "account.email" button shows.
Future<void> signInByEmail(WidgetTester tester) async {
  await tapOn(tester, find.byKey(const Key('account.email')));
  await waitFor(tester, find.byKey(const Key('email.address')));
  await tester.enterText(find.byKey(const Key('email.address')), HomesQa.email);
  await tester.tap(find.byKey(const Key('email.send')));
  await waitFor(tester, find.byKey(const Key('email.code')));
  await tester.enterText(find.byKey(const Key('email.code')), HomesQa.code);
  await pumpFor(tester, const Duration(seconds: 2));
}

/// Settings → Account, signed in.
Future<void> signInFromSettings(WidgetTester tester) async {
  unawaited(GetIt.I<GoRouter>().push(AccountPaths.account));
  await waitFor(tester, find.byKey(const Key('account.email')));
  await signInByEmail(tester);
  await waitFor(tester, find.byKey(const Key('account.signedIn')));
  result('signed in as ${HomesQa.email}');
}

/// Opens "Add camera" and fills it in: an RTSP link through "Other camera"
/// when [HomesQa.cameraMainUrl] is set, else the address typed by hand (the
/// hub asks each of its drivers). Stops after tapping Add.
Future<void> addCameraByHand(WidgetTester tester) async {
  GetIt.I<GoRouter>().go(AppRoutes.cameras);
  await pumpFor(tester, const Duration(seconds: 1));
  unawaited(GetIt.I<GoRouter>().push(AppRoutes.addCamera));
  await waitFor(
    tester,
    find.byKey(const Key('add.address')),
    timeout: const Duration(seconds: 40),
  );
  if (HomesQa.cameraMainUrl.isNotEmpty) {
    await tapOn(tester, find.byKey(const Key('add.other')));
    // Other camera lists brands first (ADR 0052); a link is one tap more.
    await waitFor(tester, find.byKey(const Key('add.paste')));
    await tapOn(tester, find.byKey(const Key('add.paste')));
    await waitFor(tester, find.byKey(const Key('add.rtspMain')));
    await tester.enterText(
      find.byKey(const Key('add.rtspMain')),
      HomesQa.cameraMainUrl,
    );
    await tester.enterText(
      find.byKey(const Key('add.rtspUser')),
      HomesQa.cameraUser,
    );
    await tester.enterText(
      find.byKey(const Key('add.rtspPassword')),
      HomesQa.cameraPass,
    );
    await tester.enterText(
      find.byKey(const Key('add.rtspName')),
      HomesQa.cameraName,
    );
    await tapOn(tester, find.byKey(const Key('add.rtspSubmit')));
    return;
  }
  await tester.enterText(
    find.byKey(const Key('add.address')),
    HomesQa.cameraHost,
  );
  await tapOn(tester, find.byKey(const Key('add.useAddress')));
  // A test camera with a login refuses the factory one: its password next.
  if (await addedOnFactoryLogin(tester)) return;
  await tester.enterText(
    find.byKey(const Key('add.username')),
    HomesQa.cameraUser,
  );
  await tester.enterText(
    find.byKey(const Key('add.password')),
    HomesQa.cameraPass,
  );
  await tester.enterText(find.byKey(const Key('add.name')), HomesQa.cameraName);
  await tapOn(tester, find.byKey(const Key('add.submit')));
}
