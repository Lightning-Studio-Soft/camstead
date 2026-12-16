import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'homes_support.dart';
import 'support.dart';

/// Restore, part 2 (contracts/homes.md §2), on a fresh install after
/// restore_link_test.dart: Welcome → Restore → sign in → the account's
/// homes → Rejoin from the home network → the home's cameras, as owner.
///
///   --dart-define=CLOUD_URL=… ACCOUNT_EMAIL=… E2E_EMAIL_CODE=…
///   [--dart-define=CAMERA_NAME=… (to wait for that camera in the grid)]
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('welcome, sign in, rejoin as owner', (tester) async {
    HomesQa.check(pair: false);
    await launchApp(tester, env: Env.fromDefines());
    final sessions = GetIt.I<HubSessions>();
    expect(sessions.hubs, isEmpty, reason: 'a fresh install');

    await tapOn(tester, find.byKey(const Key('welcome.restore')));
    await waitFor(tester, find.byKey(const Key('restore.signIn')));
    await signInByEmail(tester);
    final rejoin = find.byWidgetPredicate(
      (w) =>
          w.key is ValueKey<String> &&
          (w.key! as ValueKey<String>).value.startsWith('homes.rejoin.'),
    );
    await waitFor(tester, rejoin, timeout: const Duration(seconds: 30));
    result('the account lists ${rejoin.evaluate().length} home(s)');
    await shot(tester, 'restore_04_homes');

    final started = DateTime.now();
    await tester.tap(rejoin.first);
    await waitUntil(
      tester,
      'rejoined',
      () => sessions.hasHub,
      timeout: const Duration(seconds: 40),
    );
    result(
      'rejoined in ${DateTime.now().difference(started).inMilliseconds} ms '
      'as ${sessions.activeHub?.role.name}',
    );
    expect(sessions.activeHub?.role, HubRole.owner);
    if (const String.fromEnvironment('CAMERA_NAME').isNotEmpty) {
      await waitFor(
        tester,
        find.textContaining(HomesQa.cameraName),
        timeout: const Duration(seconds: 30),
      );
    }
    await pumpFor(tester, const Duration(seconds: 4));
    await shot(tester, 'restore_05_rejoined');

    unawaited(GetIt.I<GoRouter>().push(SettingsPaths.hub));
    await waitFor(tester, find.text('Owner'));
    await waitFor(tester, find.textContaining('***@'));
    await shot(tester, 'restore_06_owner');
  });
}
