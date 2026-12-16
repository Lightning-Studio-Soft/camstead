import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/links/incoming_links.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// A real Tapo added from the Linux desktop app, as a user does
/// (docs/qa/2026-12-04-v1/tapo/desktop.sh): the app joins a fresh hub
/// (PAIR_URI, approved as an admin by the host), Add camera, the Tapo that
/// discovery found, one wrong password, then the Camera Account, then live
/// view. The login comes from `--dart-define-from-file` with a file kept
/// outside the repository (`TAPO_CAM_USER`, `TAPO_CAM_PASS`); never
/// printed. Screens show a real home: the shots go to a private/ folder.
const pairUri = String.fromEnvironment('PAIR_URI');
const camHost = String.fromEnvironment('CAM_HOST');
const tapoUser = String.fromEnvironment('TAPO_CAM_USER');
const tapoPass = String.fromEnvironment('TAPO_CAM_PASS');

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'a Tapo found on the network, added with its Camera Account',
    timeout: const Timeout(Duration(minutes: 10)),
    (tester) async {
      expect(pairUri, startsWith('camstead://pair?'));
      expect(camHost, isNotEmpty);
      expect(tapoPass, isNotEmpty);
      await launchApp(tester);
      final sessions = GetIt.I<HubSessions>();
      if (sessions.isDemo) await sessions.leaveDemo();
      GetIt.I<GoRouter>().go(IncomingLinks.routeFor(Uri.parse(pairUri))!);
      await waitFor(tester, find.byKey(const Key('pair.submit')));
      await tester.tap(find.byKey(const Key('pair.submit')).first);
      await waitFor(
        tester,
        find.byKey(const Key('pair.waiting')),
        timeout: const Duration(seconds: 30),
      );
      debugPrint('CAMSTEAD_STEP waiting');
      await waitFor(
        tester,
        find.byKey(const Key('pair.open')),
        timeout: const Duration(minutes: 3),
      );
      await tester.tap(find.byKey(const Key('pair.open')));
      await finishAwaySetup(tester);
      await waitFor(tester, find.byKey(const Key('cameras.add')));
      await pumpFor(tester, const Duration(seconds: 2));
      await shot(tester, '01_cameras_empty');

      // Add camera: discovery.
      await tapOn(tester, find.byKey(const Key('cameras.add')));
      final found = find.byKey(const Key('add.device.$camHost'));
      final t0 = DateTime.now();
      await waitFor(tester, found, timeout: const Duration(seconds: 30));
      result(
        'discovery listed it after '
        '${DateTime.now().difference(t0).inMilliseconds} ms',
      );
      await pumpFor(tester, const Duration(seconds: 1));
      final row = find.descendant(of: found, matching: find.byType(Text));
      result(
        'its row: '
        '${row.evaluate().map((e) => (e.widget as Text).data).join(' | ')}',
      );
      await shot(tester, '02_discovered');

      // Its form.
      await tapOn(tester, found);
      await pumpFor(tester, const Duration(seconds: 2));
      final texts = find
          .byType(Text)
          .evaluate()
          .map((e) => (e.widget as Text).data)
          .whereType<String>()
          .toList();
      result('the form says: ${texts.join(' | ')}');
      final user = find.byKey(const Key('add.username'));
      final presetUser = find.byKey(const Key('add.presetUser'));
      final byPreset = presetUser.evaluate().isNotEmpty;
      result('form: ${byPreset ? 'the Tapo preset' : 'the camera login'}');
      final userField = byPreset ? presetUser : user;
      final passField = byPreset
          ? find.byKey(const Key('add.presetPassword'))
          : find.byKey(const Key('add.password'));
      final submit = byPreset
          ? find.byKey(const Key('add.presetSubmit'))
          : find.byKey(const Key('add.submit'));
      final prefilled =
          tester.widget<TextField>(userField).controller?.text ?? '';
      result(
        'the user field starts as "${prefilled.isEmpty ? '' : (prefilled == 'admin' ? 'admin' : '<other>')}"',
      );
      await shot(tester, '03_form');

      // One wrong password.
      await tester.enterText(userField, tapoUser);
      await tester.enterText(passField, 'not-the-password-1');
      FocusManager.instance.primaryFocus?.unfocus();
      await pumpFor(tester, const Duration(milliseconds: 500));
      await tapOn(tester, submit);
      await waitFor(
        tester,
        find.byWidgetPredicate(
          (w) => w is TextField && w.decoration?.errorText != null,
        ),
        timeout: const Duration(seconds: 60),
      );
      final error = find
          .byWidgetPredicate(
            (w) => w is TextField && w.decoration?.errorText != null,
          )
          .evaluate()
          .map((e) => (e.widget as TextField).decoration!.errorText)
          .first;
      result('a wrong password says: $error');
      await pumpFor(tester, const Duration(seconds: 1));
      await shot(tester, '04_wrong_password');

      // The Camera Account.
      await tester.enterText(userField, tapoUser);
      await tester.enterText(passField, tapoPass);
      FocusManager.instance.primaryFocus?.unfocus();
      await pumpFor(tester, const Duration(milliseconds: 500));
      final t1 = DateTime.now();
      await tapOn(tester, submit);
      await waitFor(
        tester,
        find.byKey(const Key('add.done')),
        timeout: const Duration(seconds: 90),
      );
      result('added in ${DateTime.now().difference(t1).inMilliseconds} ms');
      await pumpFor(tester, const Duration(seconds: 2));
      await shot(tester, '05_added');
      await tapOn(tester, find.byKey(const Key('add.done')));
      await pumpFor(tester, const Duration(seconds: 3));

      final cams = (await sessions.require.cameras()).valueOrNull ?? const [];
      result(
        'cameras: '
        '${cams.map((c) => '${c.name} · ${c.brand} · ${c.model} · ${c.status.name}').join(', ')}',
      );
      await shot(tester, '06_cameras');

      // Live.
      final name = cams.first.name;
      await tapOn(tester, find.textContaining(name).first);
      final t2 = DateTime.now();
      await waitFor(
        tester,
        find.text('Live · Standard'),
        timeout: const Duration(seconds: 30),
      );
      result(
        'live (sub) in ${DateTime.now().difference(t2).inMilliseconds} ms',
      );
      await pumpFor(tester, const Duration(seconds: 6));
      await shot(tester, '07_live');
    },
  );
}
