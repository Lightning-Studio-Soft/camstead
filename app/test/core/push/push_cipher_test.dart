import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:clock/clock.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  final vector = (jsonDecode(
    File('../contracts/fixtures/push/event.json').readAsStringSync(),
  ) as Map).cast<String, dynamic>();
  final plaintext = (vector['plaintext'] as Map).cast<String, dynamic>();
  final expected = HubEvent.fromJson(
    (plaintext['event'] as Map).cast<String, dynamic>(),
  );
  final time = expected.startedAt;
  late MemorySecretStore secrets;
  late PushCipher cipher;
  setUp(() async {
    secrets = MemorySecretStore();
    await secrets.write(PushCipher.seedKey, vector['deviceSeed'] as String);
    cipher = PushCipher(secrets, clock: Clock.fixed(time));
  });

  test(
    'Rust/Dart vector decrypts and persists a distinct X25519 identity',
    () async {
      expect(await cipher.publicKey(), vector['devicePublicKey']);
      final push = await cipher.decrypt(
        vector['ciphertext'] as String,
        vector['hubId'] as String,
      );
      expect(push?.event, expected);
      expect(push?.cameraName, 'Test camera');
      expect(secrets.values.containsKey(DeviceIdentity.seedKey), isFalse);
      expect(
        await PushCipher(secrets, clock: Clock.fixed(time)).publicKey(),
        await cipher.publicKey(),
      );
    },
  );

  test('concurrent first use creates one persistent key', () async {
    final store = MemorySecretStore();
    final first = PushCipher(store, clock: Clock.fixed(time));
    final keys = await Future.wait(List.generate(8, (_) => first.publicKey()));
    expect(keys.toSet(), hasLength(1));
    expect(
      await PushCipher(store, clock: Clock.fixed(time)).publicKey(),
      keys.first,
    );
  });

  test(
    'wrong hub, wrong device, tampering and malformed messages are ignored',
    () async {
      final raw = DeviceIdentity.unb64(vector['ciphertext'] as String);
      raw[raw.length - 1] ^= 1;
      expect(
        await cipher.decrypt(
          DeviceIdentity.b64(raw),
          vector['hubId'] as String,
        ),
        isNull,
      );
      expect(
        await cipher.decrypt(vector['ciphertext'] as String, 'other-hub'),
        isNull,
      );
      final other = PushCipher(MemorySecretStore(), clock: Clock.fixed(time));
      expect(
        await other.decrypt(
          vector['ciphertext'] as String,
          vector['hubId'] as String,
        ),
        isNull,
      );
      for (final bad in [
        '',
        '!',
        'a' * 8193,
        DeviceIdentity.b64(List.filled(59, 0)),
      ]) {
        expect(await cipher.decrypt(bad, vector['hubId'] as String), isNull);
      }
    },
  );

  test('the seed is the stored one, for the iOS extension', () async {
    expect(await cipher.seed(), vector['deviceSeed']);
  });

  test('an alert shown earlier still opens, at any age', () async {
    final later = PushCipher(
      secrets,
      clock: Clock.fixed(time.add(const Duration(days: 2))),
    );
    final ciphertext = vector['ciphertext'] as String;
    final hubId = vector['hubId'] as String;
    expect(await later.decrypt(ciphertext, hubId), isNull);
    expect(
      (await later.decrypt(ciphertext, hubId, anyAge: true))?.event,
      expected,
    );
  });

  test('expired and far-future events are ignored', () async {
    for (final delta in [
      const Duration(minutes: 16),
      const Duration(minutes: -16),
    ]) {
      final c = PushCipher(secrets, clock: Clock.fixed(time.add(delta)));
      expect(
        await c.decrypt(
          vector['ciphertext'] as String,
          vector['hubId'] as String,
        ),
        isNull,
      );
    }
  });
}
