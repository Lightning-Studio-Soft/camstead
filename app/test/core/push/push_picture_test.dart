import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/core/push/push_picture.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:clock/clock.dart';
import 'package:cryptography/cryptography.dart';
import 'package:dio/dio.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter_test/flutter_test.dart';

/// The hub's helper, answering each fetch from [answers] (then 404).
class FakeHelper implements HttpClientAdapter {
  FakeHelper(this.answers);
  final List<(int, Object?)> answers;
  final asked = <String>[];

  @override
  Future<ResponseBody> fetch(
    RequestOptions options,
    Stream<Uint8List>? requestStream,
    Future<void>? cancelFuture,
  ) async {
    asked.add(options.uri.toString());
    final (status, body) = answers.isEmpty ? (404, null) : answers.removeAt(0);
    return ResponseBody.fromString(
      jsonEncode(
        body ??
            {
              'error': {'code': 'not_found', 'message': 'Not found'},
            },
      ),
      status,
      headers: {
        Headers.contentTypeHeader: ['application/json'],
      },
    );
  }

  @override
  void close({bool force = false}) {}
}

/// Seals a push to the phone as the hub does (push v1), for tests.
Future<String> sealPush(
  String devicePublicKey,
  String hubId,
  Map<String, Object?> plain,
) async {
  final ephemeral = await X25519().newKeyPair();
  final shared = await X25519().sharedSecretKey(
    keyPair: ephemeral,
    remotePublicKey: SimplePublicKey(
      DeviceIdentity.unb64(devicePublicKey),
      type: KeyPairType.x25519,
    ),
  );
  final key = await Hkdf(hmac: Hmac.sha256(), outputLength: 32).deriveKey(
    secretKey: shared,
    nonce: utf8.encode('camstead-push-v1'),
    info: utf8.encode(hubId),
  );
  final box = await Chacha20.poly1305Aead().encrypt(
    utf8.encode(jsonEncode(plain)),
    secretKey: key,
  );
  return DeviceIdentity.b64([
    ...(await ephemeral.extractPublicKey()).bytes,
    ...box.nonce,
    ...box.cipherText,
    ...box.mac.bytes,
  ]);
}

void main() {
  final fixture = (jsonDecode(
    File('../contracts/fixtures/push/picture.json').readAsStringSync(),
  ) as Map).cast<String, dynamic>();
  final picture = PushPicture.fromJson(fixture['picture'])!;
  final sealed = fixture['sealed'] as String;
  final plain = DeviceIdentity.unb64(fixture['plain'] as String);

  test('the Rust/Dart/Swift picture opens only with its key and id', () async {
    expect(await picture.open(DeviceIdentity.unb64(sealed)), plain);
    final moved = PushPicture(id: DeviceIdentity.b64([0]), key: picture.key);
    expect(await moved.open(DeviceIdentity.unb64(sealed)), isNull);
    final tampered = DeviceIdentity.unb64(sealed)..[20] ^= 1;
    expect(await picture.open(tampered), isNull);
    expect(await picture.open([1, 2, 3]), isNull);
  });

  test('only well-formed ids and keys are read', () {
    expect(PushPicture.fromJson(null), isNull);
    expect(PushPicture.fromJson({'id': 'short', 'key': picture.key}), isNull);
    expect(PushPicture.fromJson({'id': picture.id, 'key': 'AAAA'}), isNull);
    expect(PushPicture.fromJson({'id': picture.id, 'key': '!!'}), isNull);
    expect(PushPicture.fromJson({'id': picture.id, 'key': 7}), isNull);
  });

  test('a push names its picture', () async {
    final secrets = MemorySecretStore();
    final now = DateTime.utc(2026, 10, 12, 20);
    final cipher = PushCipher(secrets, clock: Clock.fixed(now));
    final event = HubEvent(
      id: 'e1',
      cameraId: 'c1',
      kind: Detection.person,
      startedAt: now,
      hasSnapshot: false,
    );
    final base = {
      'v': 1,
      'hubId': 'hub-1',
      'kind': 'event',
      'event': event.toJson(),
      'cameraName': 'Porch',
      'title': 'Person',
      'body': 'Porch',
    };
    final key = await cipher.publicKey();
    final withPicture = await cipher.decrypt(
      await sealPush(key, 'hub-1', {...base, 'picture': fixture['picture']}),
      'hub-1',
    );
    expect(withPicture?.picture?.id, picture.id);
    final without = await cipher.decrypt(
      await sealPush(key, 'hub-1', base),
      'hub-1',
    );
    expect(without, isNotNull);
    expect(without!.picture, isNull);
    final bad = await cipher.decrypt(
      await sealPush(key, 'hub-1', {
        ...base,
        'picture': {'id': 'x', 'key': 'y'},
      }),
      'hub-1',
    );
    expect(bad?.picture, isNull, reason: 'the alert still shows, as words');
  });

  test('a tapped iOS alert opens its event with the picture', () async {
    final secrets = MemorySecretStore();
    final now = DateTime.utc(2026, 10, 12, 20);
    final cipher = PushCipher(secrets, clock: Clock.fixed(now));
    final event = HubEvent(
      id: 'e1',
      cameraId: 'c1',
      kind: Detection.person,
      startedAt: now,
      hasSnapshot: false,
    );
    final delivery = PushDelivery(
      cipher: cipher,
      hubIds: () async => ['hub-1'],
    );
    final key = await cipher.publicKey();
    Future<PushOpen?> tapped(Map<String, Object?> extra) async {
      final data = {
        'v': '1',
        'ciphertext': await sealPush(key, 'hub-1', {
          'v': 1,
          'hubId': 'hub-1',
          'kind': 'event',
          'event': event.toJson(),
          'cameraName': 'Porch',
          'title': 'Person',
          'body': 'Porch',
          ...extra,
        }),
      };
      return PushOpen.parse((await delivery.opened(data))!);
    }

    final open = (await tapped({'picture': fixture['picture']}))! as OpenEvent;
    expect(open.picture?.id, picture.id);
    expect(open.picture?.key, picture.key);
    expect(open.cameraName, 'Porch');
    expect(((await tapped({}))! as OpenEvent).picture, isNull);
  });

  group("fetching from the hub's helper", () {
    PictureFetcher fetcher(FakeHelper helper) => PictureFetcher(
      dio: Dio()..httpClientAdapter = helper,
      sleep: (_) async {},
    );

    test("waits while the hub hasn't left it yet", () async {
      final helper = FakeHelper([
        (404, null),
        (404, null),
        (200, {'picture': sealed}),
      ]);
      expect(
        await fetcher(helper).fetch('https://helper.example/', picture),
        plain,
      );
      expect(helper.asked, [
        for (var i = 0; i < 3; i++)
          'https://helper.example/v1/relay/pictures/${picture.id}',
      ]);
    });

    test('gives up after about ten seconds', () async {
      var waited = Duration.zero;
      final helper = FakeHelper([]);
      final f = PictureFetcher(
        dio: Dio()..httpClientAdapter = helper,
        sleep: (d) async => waited += d,
      );
      expect(await f.fetch('https://helper.example', picture), isNull);
      expect(waited, const Duration(seconds: 10));
      expect(helper.asked, hasLength(PictureFetcher.defaultWaits.length));
    });

    test('nothing from other addresses or odd answers', () async {
      expect(
        await fetcher(FakeHelper([])).fetch('file:///etc/passwd', picture),
        isNull,
      );
      final odd = FakeHelper([
        (200, {'picture': 7}),
      ]);
      expect(await fetcher(odd).fetch('https://h', picture), isNull);
      expect(odd.asked, hasLength(1), reason: 'not tried again');
      final other = FakeHelper([
        (200, {'picture': DeviceIdentity.b64(List.filled(64, 1))}),
      ]);
      expect(await fetcher(other).fetch('https://h', picture), isNull);
    });
  });

  test('the picture rides in the alert, still private on the lock '
      'screen when asked', () {
    final jpeg = Uint8List.fromList(plain);
    final shown = eventNotificationDetails(
      channelName: 'History',
      hidePictures: false,
      picture: jpeg,
    );
    expect(shown.visibility, NotificationVisibility.public);
    expect(shown.styleInformation, isA<BigPictureStyleInformation>());
    expect(shown.largeIcon, isA<ByteArrayAndroidBitmap>());
    expect(shown.onlyAlertOnce, isTrue, reason: 'no second sound');

    final hidden = eventNotificationDetails(
      channelName: 'History',
      hidePictures: true,
      picture: jpeg,
    );
    expect(hidden.visibility, NotificationVisibility.private);
    expect(hidden.styleInformation, isA<BigPictureStyleInformation>());
  });
}
