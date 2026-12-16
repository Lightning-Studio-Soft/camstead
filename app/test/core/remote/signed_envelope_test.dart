import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/remote/signed_envelope.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:clock/clock.dart';
import 'package:flutter_test/flutter_test.dart';

Json signalingFixture() => asJson(
  jsonDecode(
    File('../contracts/fixtures/signaling/session.json').readAsStringSync(),
  ),
);

void main() {
  final f = signalingFixture();
  final env = asJson(f['envelope']);
  final clock = Clock.fixed(DateTime.utc(2026, 10, 5, 12));
  final codec = SignedEnvelope(clock: clock);
  Future<Json> open({
    Json? envelope,
    String? session,
    String? key,
    String? from,
    int after = 0,
  }) => codec.open(
    envelope: envelope ?? env,
    from: from ?? env['from'] as String,
    publicKey: key ?? f['publicKey'] as String,
    sessionId: session ?? f['sessionId'] as String,
    afterSeq: after,
  );

  test(
    'Rust/Dart signed fixture verifies and device signing matches',
    () async {
      expect((await open())['kind'], 'answer');
      final secrets = MemorySecretStore();
      await secrets.write(
        DeviceIdentity.seedKey,
        DeviceIdentity.b64(List.generate(32, (i) => i)),
      );
      final identity = DeviceIdentity(secrets: secrets);
      final sealed = await codec.seal(
        identity: identity,
        from: env['from'] as String,
        sessionId: f['sessionId'] as String,
        seq: 1,
        body: await open(),
      );
      expect(sealed, env);
    },
  );

  test('the presence fixture is what this phone signs', () async {
    final p = asJson(
      jsonDecode(
        File('../contracts/fixtures/signaling/presence.json')
            .readAsStringSync(),
      ),
    );
    final secrets = MemorySecretStore();
    await secrets.write(
      DeviceIdentity.seedKey,
      DeviceIdentity.b64(List.generate(32, (i) => i)),
    );
    final identity = DeviceIdentity(secrets: secrets);
    expect(await identity.publicKey(), p['publicKey']);
    final envelope = asJson(p['envelope']);
    final sealed = await codec.seal(
      identity: identity,
      from: envelope['from'] as String,
      sessionId: p['sessionId'] as String,
      seq: 1,
      body: asJson(p['decodedBody']),
    );
    expect(sealed, envelope);
  });

  for (final change in <String, Future<Json> Function()>{
    'other session': () => open(session: 'different'),
    'other sender': () => open(from: 'other hub'),
    'replayed sequence': () => open(after: 1),
    'changed body': () =>
        open(envelope: {...env, 'body': DeviceIdentity.b64(utf8.encode('{}'))}),
    'stale answer': () =>
        open(envelope: {...env, 'sentAt': '2026-10-05T11:58:59Z'}),
    'future answer': () =>
        open(envelope: {...env, 'sentAt': '2026-10-05T12:01:01Z'}),
    'malformed key': () => open(key: 'bad'),
    'malformed signature': () => open(envelope: {...env, 'signature': '!'}),
  }.entries) {
    test('rejects ${change.key}', () async {
      await expectLater(
        change.value(),
        throwsA(
          isA<AppFailure>().having(
            (e) => e.kind,
            'kind',
            FailureKind.pinMismatch,
          ),
        ),
      );
    });
  }
}
