import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Camera passwords in Phone only, sealed with a key the Keychain or
/// Keystore holds (ADR 0044). `docs/qa/2026-10-17-phone-keystore/
/// keystore_qa.sh` runs it in phases, reading the hub's database between
/// them with `run-as`:
/// - `PHASE=add`: a clean start, Phone only, an RTSP test camera with a
///   login (`RTSP_URL`, `RTSP_SUB`, `RTSP_USER`, `RTSP_PASS`), live video.
///   It only uses what builds before ADR 0044 had, so the same file adds
///   the camera with a build that kept the password in plain text.
/// - `PHASE=reopen`: the app again, the same data: live video (after the
///   first start with a key, the password was sealed in place).
/// - `PHASE=lost`: the key is gone (the script deleted it): the app asks
///   for the camera's password in one line, then live video.
const _phase = String.fromEnvironment('PHASE', defaultValue: 'add');
const _rtsp = String.fromEnvironment('RTSP_URL');
const _rtspSub = String.fromEnvironment('RTSP_SUB');
const _user = String.fromEnvironment('RTSP_USER');
const _password = String.fromEnvironment('RTSP_PASS');

final Finder _tile = find.byWidgetPredicate(
  (w) =>
      w.key is ValueKey<String> &&
      (w.key! as ValueKey<String>).value.startsWith('camera.'),
);

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('camera passwords in Phone only: $_phase', (tester) async {
    expect(
      _rtsp.isNotEmpty && _password.isNotEmpty,
      isTrue,
      reason: 'RTSP_URL and RTSP_PASS',
    );
    switch (_phase) {
      case 'add':
        await _add(tester);
      case 'reopen':
        await launchApp(tester);
        await _watch(tester, 'keystore_reopen');
      case 'lost':
        await launchApp(tester);
        await _giveAgain(tester);
        await _watch(tester, 'keystore_lost');
      default:
        fail('PHASE is add, reopen or lost');
    }
  });
}

Future<void> _add(WidgetTester tester) async {
  await launchApp(tester);
  if (GetIt.I<PhoneHub>().hubId != null || GetIt.I<HubSessions>().hasHub) {
    await GetIt.I<HubSessions>().forgetAll();
    await GetIt.I<PhoneHub>().erase();
    await launchApp(tester);
  }
  await waitFor(tester, find.byKey(const Key('welcome.start')));
  await tester.tap(find.byKey(const Key('welcome.start')));
  await waitFor(tester, find.byKey(const Key('add.address')));
  await tester.ensureVisible(find.byKey(const Key('add.other')));
  await tester.tap(find.byKey(const Key('add.other')));
  // Other camera lists brands first (ADR 0052); a link is one tap more.
  await waitFor(tester, find.byKey(const Key('add.paste')));
  await tapOn(tester, find.byKey(const Key('add.paste')));
  await waitFor(tester, find.byKey(const Key('add.rtspMain')));
  await tester.enterText(find.byKey(const Key('add.rtspMain')), _rtsp);
  if (_rtspSub.isNotEmpty) {
    await tester.enterText(find.byKey(const Key('add.rtspSub')), _rtspSub);
  }
  await tester.enterText(find.byKey(const Key('add.rtspUser')), _user);
  await tester.enterText(find.byKey(const Key('add.rtspPassword')), _password);
  await tester.enterText(find.byKey(const Key('add.rtspName')), 'Garden');
  await tester.ensureVisible(find.byKey(const Key('add.rtspSubmit')));
  await tester.tap(find.byKey(const Key('add.rtspSubmit')));
  await waitFor(
    tester,
    find.byKey(const Key('add.done')),
    timeout: const Duration(seconds: 60),
  );
  result('camera added');
  await tester.tap(find.byKey(const Key('add.done')));
  await _watch(tester, 'keystore_add');
}

/// The camera's tile, then live video.
Future<void> _watch(WidgetTester tester, String name) async {
  await waitFor(tester, _tile, timeout: const Duration(seconds: 30));
  await pumpFor(tester, const Duration(seconds: 3));
  await shot(tester, '${name}_cameras');
  final live = DateTime.now();
  await tester.tap(_tile.first);
  await waitFor(
    tester,
    find.text('Live · Standard'),
    timeout: const Duration(seconds: 30),
  );
  result(
    '$name: first frame in ${DateTime.now().difference(live).inMilliseconds} ms',
  );
  await pumpFor(tester, const Duration(seconds: 3));
  await shot(tester, '${name}_live');
}

/// The key was lost: the grid asks for the passwords, one line a camera.
Future<void> _giveAgain(WidgetTester tester) async {
  final banner = find.byKey(const Key('cameras.passwordsNeeded'));
  await waitFor(tester, banner, timeout: const Duration(seconds: 30));
  result('the app asks for the password again');
  await shot(tester, 'keystore_lost_asks');
  await tester.tap(banner);
  final field = find.byWidgetPredicate(
    (w) =>
        w.key is ValueKey<String> &&
        (w.key! as ValueKey<String>).value.startsWith('passwords.field.'),
  );
  await waitFor(tester, field);
  final id = (field.evaluate().first.widget.key! as ValueKey<String>).value
      .substring('passwords.field.'.length);
  await tester.enterText(field.first, _password);
  await shot(tester, 'keystore_lost_sheet');
  await tester.tap(find.byKey(Key('passwords.save.$id')));
  await waitFor(
    tester,
    find.byKey(Key('passwords.saved.$id')),
    timeout: const Duration(seconds: 30),
  );
  result('the password was taken');
  await shot(tester, 'keystore_lost_saved');
  await tester.tap(find.byKey(const Key('passwords.done')));
  await pumpFor(tester, const Duration(seconds: 2));
}

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');
