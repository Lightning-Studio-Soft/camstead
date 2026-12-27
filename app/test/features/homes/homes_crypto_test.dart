import 'dart:convert';
import 'dart:io';
import 'dart:math';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/homes/domain/homes_crypto.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:clock/clock.dart';
import 'package:flutter_test/flutter_test.dart';

Json _vector(String path) =>
    asJson(jsonDecode(File('../contracts/fixtures/$path').readAsStringSync()));

/// The crypto vectors of contracts/homes.md, checked here as the hub and
/// the cloud check them from Rust.
void main() {
  group('recovery code (backup_vector.json)', () {
    final v = _vector('homes/backup_vector.json');
    final printed = v['recoveryCode'] as String;

    test('reads the printed code into its 20 bytes', () {
      final code = RecoveryCode.tryParse(printed)!;
      expect(DeviceIdentity.b64(code.bytes), v['secret']);
      expect(code.grouped, printed);
      expect(code.plain, printed.replaceAll('-', ''));
    });

    test('reads it however it was typed', () {
      final plain = printed.replaceAll('-', '');
      final sloppy = plain
          .toLowerCase()
          .replaceAll('0', 'o')
          .replaceAll('1', 'l')
          .split('')
          .join(' ');
      expect(RecoveryCode.tryParse(sloppy), RecoveryCode.tryParse(printed));
      expect(
        RecoveryCode.tryParse(plain.replaceAll('1', 'I')),
        RecoveryCode.tryParse(printed),
      );
    });

    test("refuses what isn't a code", () {
      expect(RecoveryCode.tryParse(''), isNull);
      expect(RecoveryCode.tryParse(printed.substring(1)), isNull);
      expect(RecoveryCode.tryParse('${printed}A'), isNull);
      // U isn't in Crockford's alphabet.
      expect(RecoveryCode.tryParse('U${printed.substring(1)}'), isNull);
    });

    test("derives the hub's key and key id, which open the backup", () async {
      final code = RecoveryCode.tryParse(printed)!;
      final key = await BackupKey.derive(code, v['hubId'] as String);
      expect(key.key, v['key']);
      expect(key.id, v['keyId']);
      final plain = await key.open(v['sealed'] as String);
      expect(utf8.decode(plain!), v['plaintext']);
      expect(key.toString(), isNot(contains(key.key)));
    });

    test('another hub id gives another key, which opens nothing', () async {
      final code = RecoveryCode.tryParse(printed)!;
      final other = await BackupKey.derive(code, 'another-hub');
      expect(other.key, isNot(v['key']));
      expect(await other.open(v['sealed'] as String), isNull);
    });

    test('new codes are 20 random bytes in 8 groups of 4', () {
      final a = RecoveryCode.generate(Random(1));
      final b = RecoveryCode.generate(Random(2));
      expect(a.bytes, hasLength(20));
      expect(a, isNot(b));
      expect(a.grouped.split('-'), hasLength(8));
      expect(a.grouped.split('-').every((g) => g.length == 4), isTrue);
      expect(RecoveryCode.tryParse(a.grouped), a);
      expect(a.toString(), isNot(contains(a.plain)));
    });
  });

  group('alert history (history_vector.json)', () {
    final v = _vector('homes/history_vector.json');
    final entry = asJson(v['entry']);
    final key = HistoryKey(
      hubId: v['hubId'] as String,
      key: v['key'] as String,
    );

    test('the stream comes from the key', () async {
      expect(await key.stream(), v['stream']);
    });

    test("an entry opens to the alert's push plaintext", () async {
      final plain = await key.open(
        entry['id'] as String,
        entry['sealed'] as String,
      );
      expect(plain, v['plaintext']);
    });

    test('another entry id, hub or key opens nothing', () async {
      final sealed = entry['sealed'] as String;
      expect(await key.open('other-id', sealed), isNull);
      final otherHub = HistoryKey(hubId: 'other', key: v['key'] as String);
      expect(await otherHub.open(entry['id'] as String, sealed), isNull);
      final otherKey = HistoryKey(
        hubId: v['hubId'] as String,
        key: DeviceIdentity.b64(List.filled(32, 7)),
      );
      expect(await otherKey.open(entry['id'] as String, sealed), isNull);
      expect(await key.open(entry['id'] as String, 'AAAA'), isNull);
    });
  });

  group('join invite (join_invite_vector.json)', () {
    final v = _vector('homes/join_invite_vector.json');

    Future<PushCipher> cipher(String seed) async {
      final secrets = MemorySecretStore();
      await secrets.write(PushCipher.seedKey, seed);
      return PushCipher(secrets, clock: const Clock());
    }

    test('opens with the push key and the request id', () async {
      final c = await cipher(v['deviceSeed'] as String);
      expect(await c.publicKey(), v['devicePublicKey']);
      expect(
        await c.openInvite(v['invite'] as String, v['requestId'] as String),
        v['uri'],
      );
    });

    test(
      'what this app seals opens the same way, on that phone only',
      () async {
        final c = await cipher(v['deviceSeed'] as String);
        final uri = v['uri'] as String;
        final sealed = await PushCipher.sealInvite(
          uri,
          'r1',
          await c.publicKey(),
        );
        expect(sealed, isNotNull);
        expect(sealed, isNot(contains('camstead')));
        expect(await c.openInvite(sealed!, 'r1'), uri);
        expect(await c.openInvite(sealed, 'r2'), isNull);
        final other = await cipher(DeviceIdentity.b64(List.filled(32, 9)));
        expect(await other.openInvite(sealed, 'r1'), isNull);
        // Sealed anew each time; never to something that isn't a key.
        final again = await PushCipher.sealInvite(
          uri,
          'r1',
          await c.publicKey(),
        );
        expect(again, isNot(sealed));
        expect(await PushCipher.sealInvite(uri, 'r1', 'c2hvcnQ'), isNull);
        expect(await PushCipher.sealInvite(uri, 'r1', '!!'), isNull);
      },
    );

    test('another request id or phone opens nothing', () async {
      final c = await cipher(v['deviceSeed'] as String);
      expect(await c.openInvite(v['invite'] as String, 'other'), isNull);
      final other = await cipher(DeviceIdentity.b64(List.filled(32, 9)));
      expect(
        await other.openInvite(v['invite'] as String, v['requestId'] as String),
        isNull,
      );
    });
  });

  group('rejoin notice (push/notice.json)', () {
    final v = _vector('push/notice.json');
    final plain = asJson(v['plaintext']);
    final at = DateTime.parse(plain['at'] as String);

    Future<PushCipher> cipher(DateTime now) async {
      final secrets = MemorySecretStore();
      await secrets.write(PushCipher.seedKey, v['deviceSeed'] as String);
      return PushCipher(secrets, clock: Clock.fixed(now));
    }

    test('opens as a notice, not an event', () async {
      final c = await cipher(at.add(const Duration(minutes: 1)));
      final hub = v['hubId'] as String;
      final notice = await c.notice(v['ciphertext'] as String, hub);
      expect(notice!.notice, PushNotice.rejoined);
      expect(notice.deviceName, plain['deviceName']);
      expect(notice.at, at.toUtc());
      expect(await c.decrypt(v['ciphertext'] as String, hub), isNull);
      expect(
        PushDelivery.noticeTitle(AppLocalizationsEn(), notice),
        'Owner rejoined',
      );
    });

    test('a stale notice is dropped unless any age is asked', () async {
      final c = await cipher(at.add(const Duration(hours: 1)));
      final hub = v['hubId'] as String;
      expect(await c.notice(v['ciphertext'] as String, hub), isNull);
      expect(
        await c.notice(v['ciphertext'] as String, hub, anyAge: true),
        isNotNull,
      );
      expect(await c.notice(v['ciphertext'] as String, 'other-hub'), isNull);
    });

    test('an event still opens as an event', () async {
      final event = _vector('push/event.json');
      final secrets = MemorySecretStore();
      await secrets.write(PushCipher.seedKey, event['deviceSeed'] as String);
      final c = PushCipher(secrets, clock: const Clock());
      final hub = event['hubId'] as String;
      expect(
        await c.decrypt(event['ciphertext'] as String, hub, anyAge: true),
        isNotNull,
      );
      expect(
        await c.notice(event['ciphertext'] as String, hub, anyAge: true),
        isNull,
      );
    });
  });
}
