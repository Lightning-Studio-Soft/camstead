import 'dart:convert';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/remote/remote_pair.dart';
import 'package:camstead/core/remote/signed_envelope.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fakes.dart';

/// Asking for access away from home (ADR 0107, contracts/signaling.md):
/// the pair message says `requests: 1`; the hub answers `requested`, or an
/// older-style request is refused with `approval_needed`.
void main() {
  const code = 'q83vEjRWeJq83vEjRWeJq83vEjRWeJq83vEjRWeJq80';
  late RemoteHarness h;
  late Json sent;
  setUp(() async {
    h = RemoteHarness();
    await h.prepare();
  });

  Json hubInfo() => {
    'id': h.hub.id,
    'name': 'Home',
    'version': '0.1.0',
    'time': '2026-10-05T12:00:00.000Z',
    'cameraCount': 2,
    'mode': 'home',
    'publicKey': h.hub.publicKey,
    'lanAddresses': ['192.168.1.76:8443'],
    'vpnAddresses': <String>[],
  };

  void hubAnswers(Json answer) {
    h.signal.onSend = (j) async {
      final env = j['envelope'] as Json;
      sent = asJson(
        jsonDecode(utf8.decode(DeviceIdentity.unb64(env['body'] as String))),
      );
      final reply = await SignedEnvelope(clock: remoteClock).seal(
        identity: h.hubIdentity,
        from: h.hub.id,
        sessionId: j['sessionId'] as String,
        seq: 1,
        body: answer,
      );
      h.signal.input.add(
        jsonEncode({
          'type': 'signal',
          'sessionId': j['sessionId'],
          'envelope': reply,
        }),
      );
    };
  }

  Future<Result<RemotePairOutcome>> ask() => remoteAsk(
    hubId: h.hub.id,
    hubPublicKey: h.hub.publicKey,
    code: code,
    identity: h.identity,
    clock: remoteClock,
    rendezvous: Uri.parse('ws://rv.test/v1/device?role=device'),
    connectSignal: (_) async => h.signal,
    newSessionId: () => 's-ask',
    newToken: () => 'phone-made-token',
    timeout: const Duration(milliseconds: 300),
  );

  test(
    'a console code on a hub with an owner: requested, with its token',
    () async {
      hubAnswers({
        'kind': 'requested',
        'requestId': '0192a8f0-0000-7000-8000-0000000000f1',
        'expiresAt': '2026-10-06T12:00:00.000Z',
        'hub': hubInfo(),
      });
      final r = (await ask()).valueOrNull;
      expect(r, isA<RemotePairRequested>());
      final asked = r! as RemotePairRequested;
      expect(asked.requested.requestId, '0192a8f0-0000-7000-8000-0000000000f1');
      expect(asked.token, 'phone-made-token');
      expect(sent['requests'], 1);
      expect(sent['tokenHash'], remoteTokenHash('phone-made-token'));
      expect(jsonEncode(h.signal.sent), isNot(contains('phone-made-token')));
    },
  );

  test('an invite still pairs at once', () async {
    hubAnswers({
      'kind': 'paired',
      'deviceId': 'd',
      'role': 'viewer',
      'hub': hubInfo(),
    });
    expect((await ask()).valueOrNull, isA<RemotePairResult>());
  });

  test('without requests a console code is refused', () async {
    hubAnswers({'kind': 'error', 'code': 'approval_needed'});
    final r = await remotePair(
      hubId: h.hub.id,
      hubPublicKey: h.hub.publicKey,
      code: code,
      identity: h.identity,
      clock: remoteClock,
      rendezvous: Uri.parse('ws://rv.test/v1/device?role=device'),
      connectSignal: (_) async => h.signal,
      newSessionId: () => 's-old',
      timeout: const Duration(milliseconds: 300),
    );
    expect(sent.containsKey('requests'), isFalse);
    expect(r.failureOrNull?.code, 'approval_needed');
    expect(r.failureOrNull?.kind, FailureKind.forbidden);
  });

  test("another hub's answer to the request is refused", () async {
    hubAnswers({
      'kind': 'requested',
      'requestId': 'x',
      'expiresAt': '2026-10-06T12:00:00.000Z',
      'hub': {...hubInfo(), 'id': 'another-hub'},
    });
    expect((await ask()).failureOrNull?.kind, FailureKind.hubMismatch);
  });
}
