import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:clock/clock.dart';
import 'package:flutter_test/flutter_test.dart';

/// Cloud AI's caption in an alert (ADR 0116 §5, contracts/push.md).
void main() {
  final vector = (jsonDecode(
    File('../contracts/fixtures/push/event.json').readAsStringSync(),
  ) as Map).cast<String, dynamic>();
  final plaintext = (vector['plaintext'] as Map).cast<String, dynamic>();

  test(
    'an alert without a caption: a sentence naming the camera, no text',
    () async {
      final secrets = MemorySecretStore();
      await secrets.write(PushCipher.seedKey, vector['deviceSeed'] as String);
      final push = await PushCipher(secrets, clock: const Clock()).decrypt(
        vector['ciphertext'] as String,
        vector['hubId'] as String,
        anyAge: true,
      );
      expect(push!.caption, isNull);
      expect(push.title(AppLocalizationsEn()), 'Test camera saw someone');
      expect(push.body, '');
    },
  );

  test('a caption follows the camera’s name', () {
    final push = PushEvent(
      hubId: vector['hubId'] as String,
      event: HubEvent.fromJson(
        (plaintext['event'] as Map).cast<String, dynamic>(),
      ),
      cameraName: 'Porch',
      caption: 'A person walks up to the door.',
    );
    expect(push.title(AppLocalizationsEn()), 'Porch saw someone');
    expect(push.body, 'A person walks up to the door.');
  });
}
