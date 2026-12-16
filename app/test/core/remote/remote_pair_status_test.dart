import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/remote/remote_pair.dart';
import 'package:camstead/core/remote/signed_envelope.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:clock/clock.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fakes.dart';

/// Waiting for approval away from home (contracts/signaling.md, ADR 0107):
/// `contracts/fixtures/signaling/pair_status.json`, made by the hub, signs
/// and checks the same way from Dart.
void main() {
  final f = asJson(
    jsonDecode(
      File('../contracts/fixtures/signaling/pair_status.json')
          .readAsStringSync(),
    ),
  );
  final session = f['sessionId'] as String;
  final hubId = asJson(asJson(f['requested'])['hub'])['id'] as String;
  final sentAt = DateTime.parse(asJson(f['envelope'])['sentAt'] as String);
  final at = Clock.fixed(sentAt);

  /// This phone, with the fixture's key.
  Future<DeviceIdentity> phone() async {
    final secrets = MemorySecretStore();
    await secrets.write(DeviceIdentity.seedKey, f['deviceSeed'] as String);
    return DeviceIdentity(secrets: secrets);
  }

  test('the phone signs the same pairStatus as the fixture', () async {
    final identity = await phone();
    expect(await identity.publicKey(), f['publicKey']);
    final envelope = await SignedEnvelope(clock: at).seal(
      identity: identity,
      from: 'pair',
      sessionId: session,
      seq: 1,
      body: asJson(f['envelopeBody']),
    );
    expect(envelope, f['envelope']);
  });

  test("the hub's signed answers read as statuses", () async {
    final reply = await SignedEnvelope(clock: at).open(
      envelope: asJson(f['reply']),
      from: hubId,
      publicKey: f['hubPublicKey'] as String,
      sessionId: session,
      afterSeq: 0,
    );
    expect(reply, f['replyBody']);
    final approved = PairRequestStatus.fromJson(reply);
    expect(approved.state, PairRequestState.approved);
    expect(approved.role, HubRole.viewer);
    for (final a in (f['answers'] as List).cast<Json>()) {
      final status = PairRequestStatus.fromJson(a);
      expect({...status.toJson(), 'kind': 'pairStatus'}, a);
    }
    final requested = asJson(f['requested']);
    expect({
      ...PairRequested.fromJson(requested).toJson(),
      'kind': 'requested',
    }, requested);
    expect(asJson(f['pairBody'])['requests'], 1);
  });

  test(
    'remotePairStatus asks through the rendezvous and checks the answer',
    () async {
      final signal = FakeSignal();
      signal.onSend = (j) async {
        expect(j['type'], 'connect');
        expect(j['hubId'], hubId);
        expect(asJson(j['envelope'])['from'], 'pair');
        signal.input.add(
          jsonEncode({
            'type': 'signal',
            'sessionId': session,
            'envelope': f['reply'],
          }),
        );
      };
      final r = await remotePairStatus(
        hubId: hubId,
        hubPublicKey: f['hubPublicKey'] as String,
        requestId: f['requestId'] as String,
        identity: await phone(),
        clock: at,
        rendezvous: Uri.parse('ws://rv.test/v1/device?role=device'),
        connectSignal: (_) async => signal,
        newSessionId: () => session,
        timeout: const Duration(milliseconds: 300),
      );
      expect(r.valueOrNull?.state, PairRequestState.approved);
      expect(r.valueOrNull?.deviceId, '0192a8f0-0000-7000-8000-0000000000d4');
      expect(signal.sent.single['envelope'], f['envelope']);
    },
  );

  test('an answer signed by another key is refused', () async {
    final signal = FakeSignal();
    signal.onSend = (j) async => signal.input.add(
      jsonEncode({
        'type': 'signal',
        'sessionId': session,
        'envelope': f['reply'],
      }),
    );
    final r = await remotePairStatus(
      hubId: hubId,
      hubPublicKey: f['publicKey'] as String,
      requestId: f['requestId'] as String,
      identity: await phone(),
      clock: at,
      rendezvous: Uri.parse('ws://rv.test/v1/device?role=device'),
      connectSignal: (_) async => signal,
      newSessionId: () => session,
      timeout: const Duration(milliseconds: 300),
    );
    expect(r.valueOrNull, isNull);
  });
}
