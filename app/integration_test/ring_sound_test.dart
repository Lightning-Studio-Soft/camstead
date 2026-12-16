import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/core/push/ring_sound.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:clock/clock.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'ring_sound_fixtures.dart';

/// The ring sound on a phone (ADR 0119): the phone's own decoder makes
/// picked files into a ring (trimmed to 29 s, refused when not sound), and
/// a doorbell ring push shows on the channel made for it.
///   fvm flutter test integration_test/ring_sound_test.dart -d DEVICE
/// On iOS the ring itself is the notification extension's (real APNs
/// only), so only the conversion runs there. On Android the host grants POST_NOTIFICATIONS while it runs, then reads
/// `dumpsys notification` (docs/qa/2026-12-05-v1/ring-sound/android.sh).
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  const platform = MethodChannelRingSound();
  late Directory dir;

  setUpAll(() {
    dir = Directory.systemTemp.createTempSync('ring_sound');
  });

  /// [seconds] of a 16-bit mono 8 kHz tone as a WAV.
  File wav(String name, int seconds) {
    const rate = 8000;
    final n = rate * seconds;
    final b = ByteData(44 + n * 2)
      ..setUint32(0, 0x52494646) // RIFF
      ..setUint32(4, 36 + n * 2, Endian.little)
      ..setUint32(8, 0x57415645) // WAVE
      ..setUint32(12, 0x666d7420) // "fmt "
      ..setUint32(16, 16, Endian.little)
      ..setUint16(20, 1, Endian.little)
      ..setUint16(22, 1, Endian.little)
      ..setUint32(24, rate, Endian.little)
      ..setUint32(28, rate * 2, Endian.little)
      ..setUint16(32, 2, Endian.little)
      ..setUint16(34, 16, Endian.little)
      ..setUint32(36, 0x64617461) // data
      ..setUint32(40, n * 2, Endian.little);
    for (var i = 0; i < n; i++) {
      b.setInt16(44 + i * 2, (i % 18 < 9) ? 6000 : -6000, Endian.little);
    }
    return File('${dir.path}/$name')..writeAsBytesSync(b.buffer.asUint8List());
  }

  File bytes(String name, String b64) =>
      File('${dir.path}/$name')..writeAsBytesSync(base64Decode(b64));

  testWidgets('a long WAV keeps its first 29 s', (tester) async {
    final ready = await platform.prepare(wav('long.wav', 40).path);
    debugPrint(
      'RING_SOUND long: ${ready.file} ${ready.seconds}s trimmed=${ready.trimmed} uri=${ready.uri}',
    );
    expect(ready.trimmed, isTrue);
    expect(ready.seconds, closeTo(29, 0.01));
    if (Platform.isAndroid) {
      expect(ready.file, matches(RegExp(r'^camstead-ring-[0-9a-f]{8}\.wav$')));
      expect(ready.uri, startsWith('content://com.mycamstead.app.ringsound/'));
      // 8 kHz mono 16-bit: 29 s and its header.
      expect(File(ready.path).lengthSync(), 44 + 8000 * 29 * 2);
    } else {
      // iOS looks the name up in the app's Library/Sounds.
      expect(ready.file, matches(RegExp(r'^camstead-ring-[0-9a-f]{8}\.caf$')));
      expect(ready.path, contains('/Library/Sounds/'));
      expect(ready.uri, isNull);
      expect(File(ready.path).lengthSync(), greaterThan(8000 * 29 * 2));
    }
  });

  testWidgets('a short WAV stays whole', (tester) async {
    final ready = await platform.prepare(wav('short.wav', 3).path);
    expect(ready.trimmed, isFalse);
    expect(ready.seconds, closeTo(3, 0.01));
  });

  for (final (name, b64) in [
    ('tone.mp3', toneMp3),
    ('tone.m4a', toneM4a),
    ('tone.ogg', toneOgg),
  ]) {
    // iOS has no Vorbis decoder: such a file is refused there.
    final refused = Platform.isIOS && name.endsWith('.ogg');
    testWidgets(refused ? '$name is refused on iOS' : '$name is decoded', (
      tester,
    ) async {
      if (refused) {
        await expectLater(
          platform.prepare(bytes(name, b64).path),
          throwsA(isA<RingSoundUnsupported>()),
        );
        return;
      }
      final ready = await platform.prepare(bytes(name, b64).path);
      debugPrint(
        'RING_SOUND $name: ${ready.seconds}s trimmed=${ready.trimmed}',
      );
      expect(ready.seconds, closeTo(2, 0.2));
      expect(ready.trimmed, isFalse);
    });
  }

  testWidgets('what is not sound is refused', (tester) async {
    for (final f in [
      File('${dir.path}/notes.mp3')..writeAsStringSync('not a sound at all'),
      File('${dir.path}/empty.wav')..writeAsBytesSync([]),
      File('${dir.path}/missing.wav'),
    ]) {
      await expectLater(
        platform.prepare(f.path),
        throwsA(isA<RingSoundUnsupported>()),
        reason: f.path,
      );
    }
    debugPrint('RING_SOUND refused 3 of 3');
  });

  testWidgets(
    'a ring push rings with the picked sound',
    skip: !Platform.isAndroid,
    (tester) async {
      final plugin = FlutterLocalNotificationsPlugin();
      final android = plugin
          .resolvePlatformSpecificImplementation<
            AndroidFlutterLocalNotificationsPlugin
          >()!;
      // The host grants POST_NOTIFICATIONS (no prompt to tap).
      for (var i = 0; i < 60; i++) {
        if (await android.areNotificationsEnabled() ?? false) break;
        await Future<void>.delayed(const Duration(seconds: 1));
      }
      expect(await android.areNotificationsEnabled(), isTrue);

      final secrets = MemorySecretStore();
      await secrets.write(PushCipher.seedKey, _seed);
      final sounds = RingSounds(
        store: RingSoundStore(secrets),
        channels: () => android,
      );
      expect(
        await sounds.choose((
          name: 'Westminster.wav',
          path: wav('w.wav', 5).path,
        )),
        RingSoundOutcome.chosen,
      );
      final sound = (await sounds.current())!;
      final delivery = PushDelivery(
        cipher: PushCipher(
          secrets,
          clock: Clock.fixed(DateTime.parse('2026-10-12T18:04:31.250Z')),
        ),
        hubIds: () async => [_hubId],
      );
      await delivery.initialize();
      expect(await delivery.receive({'v': '1', 'ciphertext': _ring}), isTrue);
      final channels = await android.getNotificationChannels() ?? [];
      final ids = channels.map((c) => c.id).toList();
      debugPrint('RING_SOUND channels: $ids sound=${sound.uri}');
      expect(ids, contains(sound.channel));
      expect(ids.where((id) => id.startsWith('doorbell.')), [sound.channel]);
      final active = await android.getActiveNotifications();
      expect(active.map((n) => n.channelId), contains(sound.channel));
      debugPrint('RING_SOUND_SHOWN ${sound.channel}');
      // Time for the host to read dumpsys and take the shade's picture.
      await Future<void>.delayed(const Duration(seconds: 8));
    },
  );
}

// contracts/fixtures/push/ring.json (a synthetic test vector).
const _seed = 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8';
const _hubId = '0192a8f0-0000-7000-8000-000000000001';
const _ring =
    'JKiwlv4vdFkru09pVcGCRqJndCxocQPwYCiAvXci7y3zzKBNIAQOgFuMAz_jdN4bmiYrnDKJwP4PlX0Lk7pomv0M82uhODx4UuxOnukQJOdpzDWv-ImV-ajGPjN47--1mrenf5DxM9YwuVoKjfPgIam72WQT0gUMTQaln_qUEShdZLJACNoI_o-owwPDpbNHJCsRsEF6CePpigqgnyGJjD1HH7PzHxoVA-R-9kSu-CRAUkjsG1LCF274wbXGpY0j-qSqZyw-IHT7XXgBeqcKJel-xT447KDwaL4mQ3huZT8Dh0x7u4wT7gEBSroHw_H5jWZvcHe-JkBfHp0ti6bfS8UfICbM_QhKggjSlAs2XNlptf63g_3hMIr6Dr8TnhrDoojtNmWnNcW-VgP9uPN76BUYhQ7T9wR3NNFXYSiPF2P1BEDsOdFKSsjXnEvfdKUNepl6JtTTdUjsKQYY0-RK9XwF_uKyTAzlxX9Z4MKpzfHSBimTmBRxGCHzG96Da0m7f5p6CeiI2sX4IxHN3BwK8jkgHg1ejk4UxyUI0hyIhoaUTg35gytaJ846ZXgX7jT4_u-DPyJssckl1_FcOLnowIx_T1FjTOwuTQ';
