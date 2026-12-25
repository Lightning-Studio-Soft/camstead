import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:clock/clock.dart';
import 'package:flutter_test/flutter_test.dart';

/// An access request's notice (ADR 0107, push.md → Notices): sealed by the
/// hub (`contracts/fixtures/push/notice_pair_request.json`, checked from
/// Rust too), "Wants to join", and a tap opens the hub's requests.
void main() {
  final v = asJson(
    jsonDecode(
      File('../contracts/fixtures/push/notice_pair_request.json')
          .readAsStringSync(),
    ),
  );
  final plain = asJson(v['plaintext']);
  final at = DateTime.parse(plain['at'] as String);
  final hub = v['hubId'] as String;

  Future<PushCipher> cipher(DateTime now) async {
    final secrets = MemorySecretStore();
    await secrets.write(PushCipher.seedKey, v['deviceSeed'] as String);
    return PushCipher(secrets, clock: Clock.fixed(now));
  }

  test('opens as a pairRequest notice that opens the requests', () async {
    final c = await cipher(at.add(const Duration(minutes: 1)));
    final notice = await c.notice(v['ciphertext'] as String, hub);
    expect(notice!.notice, PushNotice.pairRequest);
    expect(notice.deviceName, 'Pixel 9');
    expect(await c.decrypt(v['ciphertext'] as String, hub), isNull);
    final l = AppLocalizationsEn();
    expect(PushDelivery.noticeTitle(l, notice), 'Wants to join');
    expect(PushDelivery.noticeBody(l, notice, 'Home'), 'Pixel 9 · Home');
    final open = PushOpen.parse(PushDelivery.noticePayload(notice)!);
    expect(open, isA<OpenPairRequests>());
    expect(open!.hubId, hub);
  });

  test("a rejoin's notice opens only the app", () {
    final rejoin = PushNotice(
      hubId: hub,
      notice: PushNotice.rejoined,
      deviceName: 'x',
      at: at,
    );
    expect(PushDelivery.noticePayload(rejoin), isNull);
    // Someone else of the home, by signing in (ADR 0126).
    final member = PushNotice(
      hubId: hub,
      notice: PushNotice.memberRejoined,
      deviceName: 'x',
      at: at,
    );
    expect(PushDelivery.noticePayload(member), isNull);
    expect(
      PushDelivery.noticeTitle(AppLocalizationsEn(), member),
      'Back on a new phone',
    );
  });

  test('stale, or for another hub: nothing', () async {
    final c = await cipher(at.add(const Duration(hours: 1)));
    expect(await c.notice(v['ciphertext'] as String, hub), isNull);
    expect(await c.notice(v['ciphertext'] as String, 'other-hub'), isNull);
  });
}
