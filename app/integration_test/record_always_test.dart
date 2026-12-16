import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_tile.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Recording around the clock on the camera's own card, set from the app in
/// Phone only (no hub; ADR 0033), against a real Reolink camera
/// (`--dart-define=CAM_HOST=…`; `CAM_USER`, default admin, and `CAM_PASS`,
/// empty for a reset camera's factory login; the test's own reads of the
/// camera log in as `CAM_USER` too): a long press, Camera settings, On the
/// camera, Camera recording, "Record around the clock" on, the camera's own
/// continuous
/// week read straight from it, then off again. If the test stops half way,
/// the camera's week is put back. The screens show a real home: run it into
/// a `private/` folder (rule 11).
const _host = String.fromEnvironment('CAM_HOST');
const _password = String.fromEnvironment('CAM_PASS');

void result(String s) => debugPrint('CAMSTEAD_RESULT $s');

/// The camera's own API, apart from the app: one login per call.
Future<T> _camera<T>(
  Future<T> Function(Future<List<dynamic>> Function(Map<String, Object?>) cmd)
  body,
) async {
  final client = HttpClient()..badCertificateCallback = (_, _, _) => true;
  String? token;
  Future<List<dynamic>> cmd(Map<String, Object?> request) async {
    final name = request['cmd']! as String;
    final query = token == null ? 'cmd=$name' : 'cmd=$name&token=$token';
    final req = await client.postUrl(
      Uri.parse('https://$_host/api.cgi?$query'),
    );
    req.write(jsonEncode([request]));
    final res = await req.close();
    return jsonDecode(await res.transform(utf8.decoder).join())
        as List<dynamic>;
  }

  try {
    final login = await cmd({
      'cmd': 'Login',
      'param': {
        'User': {'Version': '0', 'userName': camUser, 'password': _password},
      },
    });
    token = _at(login.first, ['value', 'Token', 'name'])! as String;
    return await body(cmd);
  } finally {
    if (token != null) {
      await cmd({'cmd': 'Logout', 'param': <String, Object?>{}});
    }
    client.close();
  }
}

/// The value at [path] in a JSON reply.
Object? _at(Object? json, List<String> path) =>
    path.fold(json, (node, key) => (node as Map?)?[key]);

Future<Map<String, dynamic>> _rec(
  Future<List<dynamic>> Function(Map<String, Object?>) cmd,
) async {
  final reply = await cmd({
    'cmd': 'GetRecV20',
    'action': 0,
    'param': {'channel': 0},
  });
  return _at(reply.first, ['value', 'Rec'])! as Map<String, dynamic>;
}

/// Hours on in the camera's continuous week (`TIMING`), and in its motion
/// week (`MD`).
Future<(int, int)> _weeks() => _camera((cmd) async {
  final table = _at(await _rec(cmd), ['schedule', 'table'])! as Map;
  int on(String key) => '1'.allMatches(table[key] as String).length;
  return (on('TIMING'), on('MD'));
});

/// Puts the camera's continuous week back to [week].
Future<void> _restore(String week) => _camera((cmd) async {
  final rec = await _rec(cmd);
  (_at(rec, ['schedule', 'table'])! as Map)['TIMING'] = week;
  await cmd({
    'cmd': 'SetRecV20',
    'param': {'Rec': rec},
  });
});

bool _switch(WidgetTester tester) => tester
    .widget<CsSwitchRow>(find.byKey(const Key('controls.recordAlways')))
    .value;

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('Phone only: record around the clock on the camera card', (
    tester,
  ) async {
    expect(_host, isNotEmpty, reason: 'CAM_HOST');
    final (before, motion) = await _weeks();
    expect(before, 0, reason: 'starts with the continuous week off');
    var restored = false;
    addTearDown(() async {
      if (!restored) await _restore('0' * 168);
    });

    await launchApp(tester);
    await waitFor(tester, find.byKey(const Key('welcome.start')));
    await tester.tap(find.byKey(const Key('welcome.start')));
    await waitFor(tester, find.byKey(const Key('add.address')));
    await tester.enterText(find.byKey(const Key('add.address')), _host);
    await tester.tap(find.byKey(const Key('add.useAddress')));
    if (!await addedOnFactoryLogin(tester)) {
      await submitCameraLogin(tester, password: _password);
    }
    await waitFor(
      tester,
      find.byKey(const Key('add.done')),
      timeout: const Duration(seconds: 60),
    );
    await tester.tap(find.byKey(const Key('add.done')));

    // A long press → Camera settings → On the camera → Camera recording.
    final tile = find.byType(CameraTile);
    await waitFor(tester, tile, timeout: const Duration(seconds: 20));
    await pumpFor(tester, const Duration(seconds: 2));
    final gesture = await tester.startGesture(tester.getCenter(tile.first));
    await pumpFor(tester, const Duration(milliseconds: 900));
    await gesture.up();
    await waitFor(tester, find.byKey(const Key('cameraActions.settings')));
    await tester.tap(find.byKey(const Key('cameraActions.settings')));
    await waitFor(tester, find.byKey(const Key('cameraSettings.onCamera')));
    await tester.tap(find.byKey(const Key('cameraSettings.onCamera')));
    await waitFor(tester, find.byKey(const Key('controls.section.recording')));
    await tester.tap(find.byKey(const Key('controls.section.recording')));
    await waitFor(
      tester,
      find.byKey(const Key('controls.recordAlways')),
      timeout: const Duration(seconds: 30),
    );
    expect(_switch(tester), isFalse);
    await pumpFor(tester, const Duration(seconds: 1));
    await shot(tester, 'rec_01_off');
    result('Camera recording shows "Record around the clock", off');

    await tester.tap(find.byKey(const Key('controls.recordAlways')));
    await waitUntil(
      tester,
      'the switch to stay on after the camera saved it',
      () => _switch(tester),
      timeout: const Duration(seconds: 30),
    );
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'rec_02_on');
    final (on, motionOn) = await _weeks();
    expect(on, 168, reason: 'the camera records every hour');
    expect(motionOn, motion, reason: 'event recording untouched');
    result('on: the camera says $on of 168 hours, motion $motionOn as before');

    await tester.tap(find.byKey(const Key('controls.recordAlways')));
    await waitUntil(
      tester,
      'the switch to stay off after the camera saved it',
      () => !_switch(tester),
      timeout: const Duration(seconds: 30),
    );
    await pumpFor(tester, const Duration(seconds: 2));
    final (off, motionOff) = await _weeks();
    expect(off, 0);
    expect(motionOff, motion);
    restored = true;
    await shot(tester, 'rec_03_off_again');
    result('off again: $off of 168 hours, motion $motionOff');
  });
}
