import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/remote/remote_pair.dart';
import 'package:camstead/core/remote/signed_envelope.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:clock/clock.dart';
import 'package:cryptography/cryptography.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fakes.dart';

/// Pairing away from home (contracts/signaling.md): the rendezvous carries a
/// proof of the code, never the code or the token.
void main() {
  fixtureTests();
  const code = 'q83vEjRWeJq83vEjRWeJq83vEjRWeJq83vEjRWeJq80';
  late RemoteHarness h;
  setUp(() async {
    h = RemoteHarness();
    await h.prepare();
  });

  Future<Result<RemotePairResult>> pair() => remotePair(
    hubId: h.hub.id,
    hubPublicKey: h.hub.publicKey,
    code: code,
    identity: h.identity,
    clock: remoteClock,
    rendezvous: Uri.parse('ws://rv.test/v1/device?role=device'),
    connectSignal: (_) async => h.signal,
    newSessionId: () => 's-pair',
    newToken: () => 'phone-chosen-token',
    timeout: const Duration(milliseconds: 300),
  );

  /// The hub: checks the signature and proof like the Rust side, answers
  /// [answer] signed by [by].
  void hubAnswers(Json Function(Json body) answer, {DeviceIdentity? by}) {
    h.signal.onSend = (j) async {
      final env = j['envelope'] as Json;
      final body = asJson(
        jsonDecode(utf8.decode(DeviceIdentity.unb64(env['body'] as String))),
      );
      // Signed with the key the body names.
      await SignedEnvelope(clock: remoteClock).open(
        envelope: env,
        from: 'pair',
        publicKey: body['publicKey'] as String,
        sessionId: j['sessionId'] as String,
        afterSeq: 0,
      );
      final reply = await SignedEnvelope(clock: remoteClock).seal(
        identity: by ?? h.hubIdentity,
        from: h.hub.id,
        sessionId: j['sessionId'] as String,
        seq: 1,
        body: answer(body),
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
    'helperUrl': 'https://helper.test',
  };

  test('the code stays secret; the hub answers with the role', () async {
    Json? sentBody;
    hubAnswers((body) {
      sentBody = body;
      return {
        'kind': 'paired',
        'deviceId': 'new-device',
        'role': 'viewer',
        'hub': hubInfo(),
      };
    });
    final r = await pair();
    final res = r.valueOrNull!;
    expect(res.deviceId, 'new-device');
    expect(res.role, HubRole.viewer);
    expect(res.hub.helperUrl, 'https://helper.test');
    expect(res.token, 'phone-chosen-token');
    // What crossed the rendezvous: no code, no token.
    final wire = jsonEncode(h.signal.sent);
    expect(wire, isNot(contains(code)));
    expect(wire, isNot(contains('phone-chosen-token')));
    final publicKey = await h.identity.publicKey();
    expect(sentBody, {
      'kind': 'pair',
      'publicKey': publicKey,
      'deviceName': await h.identity.name(),
      'platform': h.identity.platform,
      'tokenHash': remoteTokenHash('phone-chosen-token'),
      'proof': remotePairProof(
        code: code,
        sessionId: 's-pair',
        publicKey: publicKey,
        tokenHash: remoteTokenHash('phone-chosen-token'),
      ),
    });
    expect(h.signal.sent.single['type'], 'connect');
    expect((h.signal.sent.single['envelope'] as Json)['from'], 'pair');
  });

  test('a used or wrong code says so', () async {
    hubAnswers((_) => {'kind': 'error', 'code': 'pairing_code_invalid'});
    expect((await pair()).failureOrNull?.kind, FailureKind.pairingCodeInvalid);
  });

  test('an answer signed by anyone but the hub is refused', () async {
    hubAnswers(
      (_) => {
        'kind': 'paired',
        'deviceId': 'x',
        'role': 'owner',
        'hub': hubInfo(),
      },
      by: DeviceIdentity(secrets: MemorySecretStore()),
    );
    expect((await pair()).failureOrNull?.kind, FailureKind.pinMismatch);
  });

  test('token hash and proof are the documented functions', () {
    // sha256("abc") and RFC 4231-style HMAC inputs, computed independently.
    expect(
      remoteTokenHash('abc'),
      'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad',
    );
    final a = remotePairProof(
      code: 'c',
      sessionId: 's',
      publicKey: 'k',
      tokenHash: 't',
    );
    expect(
      a,
      isNot(
        remotePairProof(
          code: 'c',
          sessionId: 's2',
          publicKey: 'k',
          tokenHash: 't',
        ),
      ),
      reason: 'bound to the session',
    );
    expect(DeviceIdentity.unb64(a), hasLength(32));
    expect(newDeviceToken(), hasLength(43));
  });
}

/// contracts/fixtures/signaling/pair.json, made by the hub: the same proof,
/// token hash and signatures from Dart.
void fixtureTests() {
  test('the hub-made pairing fixture checks out in Dart', () async {
    final f = asJson(
      jsonDecode(
        File('../contracts/fixtures/signaling/pair.json').readAsStringSync(),
      ),
    );
    final device = await Ed25519().newKeyPairFromSeed(
      DeviceIdentity.unb64(f['deviceSeed'] as String),
    );
    final publicKey = DeviceIdentity.b64(
      (await device.extractPublicKey()).bytes,
    );
    expect(publicKey, f['publicKey']);
    expect(remoteTokenHash(f['token'] as String), f['tokenHash']);
    expect(
      remotePairProof(
        code: f['code'] as String,
        sessionId: f['sessionId'] as String,
        publicKey: publicKey,
        tokenHash: f['tokenHash'] as String,
      ),
      f['proof'],
    );
    final at = Clock.fixed(DateTime.parse(f['sentAt'] as String));
    final body = await SignedEnvelope(clock: at).open(
      envelope: asJson(f['envelope']),
      from: 'pair',
      publicKey: publicKey,
      sessionId: f['sessionId'] as String,
      afterSeq: 0,
    );
    expect(body, f['decodedBody']);
    final reply = await SignedEnvelope(clock: at).open(
      envelope: asJson(f['reply']),
      from: asJson((f['replyBody'] as Json)['hub'])['id'] as String,
      publicKey: f['hubPublicKey'] as String,
      sessionId: f['sessionId'] as String,
      afterSeq: 0,
    );
    expect(reply, f['replyBody']);
    expect(HubInfo.fromJson(asJson(reply['hub'])).publicKey, f['hubPublicKey']);
  });
}
