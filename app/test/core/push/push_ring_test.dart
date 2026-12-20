import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/core/push/push_picture.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:clock/clock.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter_test/flutter_test.dart';

/// Doorbell rings in pushes (ADR 0023, contracts/push.md → Doorbell rings).
void main() {
  final fixture = (jsonDecode(
    File('../contracts/fixtures/push/ring.json').readAsStringSync(),
  ) as Map).cast<String, dynamic>();
  final hubId = fixture['hubId'] as String;
  final quiet = (fixture['quiet'] as Map).cast<String, dynamic>();
  final event = HubEvent.fromJson(
    ((fixture['plaintext'] as Map)['event'] as Map).cast<String, dynamic>(),
  );

  Future<PushCipher> cipher() async {
    final secrets = MemorySecretStore();
    await secrets.write(PushCipher.seedKey, fixture['deviceSeed'] as String);
    return PushCipher(secrets, clock: Clock.fixed(event.startedAt));
  }

  test('the Rust/Dart/Swift ring vector decrypts as a ring', () async {
    final c = await cipher();
    final loud = await c.decrypt(fixture['ciphertext'] as String, hubId);
    expect(loud!.event, event);
    expect(loud.event.kind, Detection.visitor);
    expect(loud.cameraName, 'Front Door');
    expect(loud.ring?.quiet, isFalse);
    final hushed = await c.decrypt(quiet['ciphertext'] as String, hubId);
    expect(hushed!.ring?.quiet, isTrue);
  });

  test('an ordinary alert is no ring', () async {
    final vector = (jsonDecode(
      File('../contracts/fixtures/push/event.json').readAsStringSync(),
    ) as Map).cast<String, dynamic>();
    final secrets = MemorySecretStore();
    await secrets.write(PushCipher.seedKey, vector['deviceSeed'] as String);
    final push = await PushCipher(secrets, clock: const Clock()).decrypt(
      vector['ciphertext'] as String,
      vector['hubId'] as String,
      anyAge: true,
    );
    expect(push!.ring, isNull);
    expect(PushRing.fromJson('yes'), isNull);
    expect(PushRing.fromJson(<String, dynamic>{})!.quiet, isFalse);
  });

  group('a tap', () {
    final ring = PushEvent(
      hubId: hubId,
      event: event,
      cameraName: 'Front Door',
      ring: const PushRing(),
    );
    final alert = PushEvent(hubId: hubId, event: event, cameraName: 'x');

    test('on Answer opens the camera talking', () {
      final open = PushOpen.parse(
        PushDelivery.payloadOf(ring),
        action: RingAlerts.answer,
      );
      expect(open, isA<AnswerRing>());
      expect(open!.hubId, hubId);
      expect((open as AnswerRing).event.cameraId, event.cameraId);
      expect(open.talk, isTrue);
    });

    test('on the ring itself opens the camera, the microphone off', () {
      final open = PushOpen.parse(PushDelivery.payloadOf(ring));
      expect(open, isA<AnswerRing>());
      expect((open! as AnswerRing).talk, isFalse);
      expect((open as AnswerRing).picture, isNull);
    });

    test("carries the alert's picture, for rings and events alike", () {
      final picture = PushPicture(
        id: base64Url.encode(List.filled(16, 7)).replaceAll('=', ''),
        key: base64Url.encode(List.filled(32, 9)),
      );
      PushEvent withPicture({PushRing? ring}) => PushEvent(
        hubId: hubId,
        event: event,
        cameraName: 'Front Door',
        ring: ring,
        picture: picture,
      );
      final ring =
          PushOpen.parse(
                PushDelivery.payloadOf(withPicture(ring: const PushRing())),
              )!
              as AnswerRing;
      expect(ring.picture?.id, picture.id);
      expect(ring.picture?.key, picture.key);
      final open =
          PushOpen.parse(PushDelivery.payloadOf(withPicture()))! as OpenEvent;
      expect(open.picture?.id, picture.id);
      expect(open.picture?.key, picture.key);
      expect(open.cameraName, 'Front Door', reason: 'shown before the hub');
      // No picture in the push: none in the payload.
      final plain = PushEvent(hubId: hubId, event: event, cameraName: 'x');
      expect(
        (jsonDecode(PushDelivery.payloadOf(plain)) as Map).containsKey(
          'picture',
        ),
        isFalse,
      );
      final bare = PushOpen.parse(PushDelivery.payloadOf(plain))! as OpenEvent;
      expect(bare.picture, isNull);
    });

    test('on Dismiss opens nothing', () {
      expect(
        PushOpen.parse(
          PushDelivery.payloadOf(ring),
          action: RingAlerts.dismiss,
        ),
        isNull,
      );
    });

    test('on an ordinary alert opens its event', () {
      final open = PushOpen.parse(PushDelivery.payloadOf(alert));
      expect(open, isA<OpenEvent>());
      expect((open! as OpenEvent).event, event);
      expect(PushOpen.parse('not json'), isNull);
    });

    test('alerts keep stable ids per hub and event', () {
      expect(
        PushDelivery.notificationId(hubId, event.id),
        PushDelivery.notificationId(hubId, event.id),
      );
      expect(
        PushDelivery.notificationId(hubId, event.id),
        isNot(PushDelivery.notificationId('other', event.id)),
      );
      expect(PushDelivery.notificationId(hubId, event.id), greaterThan(0));
    });
  });

  test('Android: the Doorbell channel rings, with Answer and Dismiss', () {
    final d = ringNotificationDetails(
      channelName: 'Doorbell',
      answer: 'Answer',
      dismiss: 'Dismiss',
      hidePictures: true,
    );
    expect(d.channelId, RingAlerts.channel);
    expect(d.channelId, isNot('camera_events'));
    expect(d.importance, Importance.max);
    expect(d.category, AndroidNotificationCategory.call);
    expect(d.audioAttributesUsage, AudioAttributesUsage.notificationRingtone);
    expect(
      (d.sound! as UriAndroidNotificationSound).sound,
      RingAlerts.ringtone,
    );
    expect(d.silent, isFalse);
    expect(d.fullScreenIntent, isFalse, reason: 'no extra permission');
    expect(d.visibility, NotificationVisibility.private);
    expect(d.actions!.map((a) => a.id), [
      RingAlerts.answer,
      RingAlerts.dismiss,
    ]);
    expect(d.actions!.first.showsUserInterface, isTrue, reason: 'opens');
    expect(d.actions!.last.showsUserInterface, isFalse);
    expect(d.actions!.last.cancelNotification, isTrue);

    final hushed = ringNotificationDetails(
      channelName: 'Doorbell',
      answer: 'Answer',
      dismiss: 'Dismiss',
      hidePictures: false,
      quiet: true,
    );
    expect(hushed.silent, isTrue, reason: 'quiet hours: no sound');
    expect(hushed.visibility, NotificationVisibility.public);
  });

  test('iOS: the ring category, Answer opening the app', () {
    final category = RingAlerts.iosCategory(
      answer: 'Answer',
      dismiss: 'Dismiss',
    );
    expect(category.identifier, RingAlerts.category);
    expect(category.actions.map((a) => a.identifier), [
      RingAlerts.answer,
      RingAlerts.dismiss,
    ]);
    expect(
      category.actions.first.options,
      contains(DarwinNotificationActionOption.foreground),
    );
    expect(
      category.actions.last.options,
      isNot(contains(DarwinNotificationActionOption.foreground)),
    );
  });
}
