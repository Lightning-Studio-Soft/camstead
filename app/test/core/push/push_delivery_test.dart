import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:clock/clock.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  final vector = (jsonDecode(
    File('../contracts/fixtures/push/event.json').readAsStringSync(),
  ) as Map).cast<String, dynamic>();
  final hubId = vector['hubId'] as String;
  final data = {'v': '1', 'ciphertext': vector['ciphertext'] as String};
  final expected = HubEvent.fromJson(
    ((vector['plaintext'] as Map)['event'] as Map).cast<String, dynamic>(),
  );

  Future<PushDelivery> delivery(List<String> hubIds) async {
    final secrets = MemorySecretStore();
    await secrets.write(PushCipher.seedKey, vector['deviceSeed'] as String);
    return PushDelivery(
      cipher: PushCipher(
        secrets,
        // Tapped two days later.
        clock: Clock.fixed(expected.startedAt.add(const Duration(days: 2))),
      ),
      hubIds: () async => hubIds,
    );
  }

  test('a tapped iOS alert opens its event, whatever its age', () async {
    final payload = await (await delivery(['other', hubId])).opened(data);
    final json = (jsonDecode(payload!) as Map).cast<String, dynamic>();
    expect(json['hubId'], hubId);
    expect(
      HubEvent.fromJson((json['event'] as Map).cast<String, dynamic>()),
      expected,
    );
  });

  test('a tap on an alert no paired hub can read opens nothing', () async {
    expect(await (await delivery(['other'])).opened(data), isNull);
    final paired = await delivery([hubId]);
    expect(await paired.opened({...data, 'v': '2'}), isNull);
    expect(await paired.opened({'v': '1'}), isNull);
  });

  test('hiding pictures keeps event alerts private on the lock screen', () {
    final hidden = eventNotificationDetails(
      channelName: 'History',
      hidePictures: true,
    );
    expect(hidden.visibility, NotificationVisibility.private);
    expect(hidden.styleInformation, isNull, reason: 'no picture');
    expect(hidden.largeIcon, isNull);
    expect(hidden.channelId, 'camera_events');

    final shown = eventNotificationDetails(
      channelName: 'History',
      hidePictures: false,
    );
    expect(shown.visibility, NotificationVisibility.public);
    expect(shown.importance, Importance.high);
  });
}
