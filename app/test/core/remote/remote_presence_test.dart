import 'dart:convert';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/remote/remote_presence.dart';
import 'package:camstead/core/remote/signed_envelope.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fakes.dart';

void main() {
  late RemoteHarness h;
  setUp(() async {
    h = RemoteHarness();
    await h.prepare();
  });

  Future<Result<void>> send({bool home = false}) => sendRemotePresence(
    hub: h.hub,
    identity: h.identity,
    clock: remoteClock,
    rendezvous: Uri.parse('ws://rv.test/v1/device?role=device'),
    home: home,
    connectSignal: (_) async => h.signal,
    newSessionId: () => 's-presence',
    timeout: const Duration(milliseconds: 300),
  );

  /// The hub: checks the device's report, answers with [body] signed by [by].
  void hubAnswers(Map<String, dynamic> body, {DeviceIdentity? by}) {
    h.signal.onSend = (j) async {
      final report = await SignedEnvelope(clock: remoteClock).open(
        envelope: j['envelope'] as Map<String, dynamic>,
        from: h.hub.deviceId,
        publicKey: await h.identity.publicKey(),
        sessionId: j['sessionId'] as String,
        afterSeq: 0,
      );
      expect(report, {'kind': 'presence', 'home': false});
      final ack = await SignedEnvelope(clock: remoteClock).seal(
        identity: by ?? h.hubIdentity,
        from: h.hub.id,
        sessionId: j['sessionId'] as String,
        seq: 1,
        body: body,
      );
      h.signal.input.add(
        jsonEncode({
          'type': 'signal',
          'sessionId': j['sessionId'],
          'envelope': ack,
        }),
      );
    };
  }

  test("one signed connect frame, answered by the hub's signed ack", () async {
    hubAnswers({'kind': 'ack'});
    expect((await send()).isOk, isTrue);
    expect(h.signal.sent.single['type'], 'connect');
    expect(h.signal.sent.single['hubId'], h.hub.id);
    expect(h.signal.closed, isTrue);
  });

  test('an ack from another key is not the hub', () async {
    hubAnswers({
      'kind': 'ack',
    }, by: DeviceIdentity(secrets: MemorySecretStore()));
    expect((await send()).failureOrNull?.kind, FailureKind.pinMismatch);
  });

  test('anything but an ack fails', () async {
    hubAnswers({'kind': 'answer', 'sdp': 'x'});
    expect((await send()).isOk, isFalse);
  });

  test('relay errors and silence are "could not deliver"', () async {
    h.signal.onSend = (j) async => h.signal.input.add(
      jsonEncode({
        'type': 'error',
        'code': 'hub_offline',
        'sessionId': j['sessionId'],
      }),
    );
    final r = await send();
    expect(r.failureOrNull?.kind, FailureKind.offline);
    expect(r.failureOrNull?.code, 'rendezvous_unavailable');

    h = RemoteHarness();
    await h.prepare();
    h.signal.onSend = null;
    expect((await send()).failureOrNull?.kind, FailureKind.offline);
  });

  test(
    'a relay error before the connect is sent is answered, never thrown',
    () async {
      // The hub went away: the rendezvous says so as the socket opens, while
      // the report is still being signed. Nothing may escape to the zone.
      h.signal.onSend = null;
      h.signal.input.add(jsonEncode({'type': 'error', 'code': 'hub_offline'}));
      final r = await send();
      expect(r.failureOrNull?.code, 'rendezvous_unavailable');
    },
  );
}
