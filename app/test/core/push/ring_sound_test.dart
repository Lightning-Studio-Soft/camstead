import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/core/push/ring_sound.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fake_ring_sound.dart';

/// This phone's ring sound (ADR 0119).
void main() {
  late Directory dir;
  late MemorySecretStore secrets;
  late FakeRingSoundPlatform platform;
  late int changes;

  RingSounds sounds() => RingSounds(
    store: RingSoundStore(secrets),
    platform: platform,
    onChanged: () async => changes++,
  );

  setUp(() {
    dir = Directory.systemTemp.createTempSync('ring_sound_test');
    secrets = MemorySecretStore();
    platform = FakeRingSoundPlatform(dir);
    changes = 0;
  });
  tearDown(() => dir.deleteSync(recursive: true));

  test(
    'a picked file becomes the sound, named as the person knows it',
    () async {
      final s = sounds();
      expect(await s.current(), isNull);
      final outcome = await s.choose((name: 'Big Ben.mp3', path: '/tmp/x.mp3'));
      expect(outcome, RingSoundOutcome.chosen);
      final sound = (await s.current())!;
      expect(sound.name, 'Big Ben');
      expect(sound.file, 'camstead-ring-0a1b2c3d.caf');
      expect(File(sound.path).existsSync(), isTrue);
      expect(changes, 1, reason: 'iOS rewrites the extension share');
    },
  );

  test('a long file is trimmed and says so', () async {
    platform.trimmed = true;
    expect(
      await sounds().choose((name: 'song.m4a', path: '/tmp/s.m4a')),
      RingSoundOutcome.trimmed,
    );
    expect(await sounds().current(), isNotNull);
  });

  test('a file that is no sound is refused and changes nothing', () async {
    final s = sounds();
    await s.choose((name: 'a.wav', path: '/tmp/a.wav'));
    final before = await s.current();
    platform.refuse = const RingSoundUnsupported();
    expect(
      await s.choose((name: 'notes.txt', path: '/tmp/n.txt')),
      RingSoundOutcome.unsupported,
    );
    platform.refuse = Exception('disk full');
    expect(
      await s.choose((name: 'b.wav', path: '/tmp/b.wav')),
      RingSoundOutcome.failed,
    );
    expect(await s.current(), before);
    expect(changes, 1);
  });

  test('a new sound or Default deletes the old file', () async {
    final s = sounds();
    await s.choose((name: 'a.wav', path: '/tmp/a.wav'));
    final first = (await s.current())!;
    platform.id = 'ffffffff';
    await s.choose((name: 'b.wav', path: '/tmp/b.wav'));
    expect(File(first.path).existsSync(), isFalse);
    final second = (await s.current())!;
    await s.useDefault();
    expect(File(second.path).existsSync(), isFalse);
    expect(await s.current(), isNull);
    expect(secrets.values.containsKey(RingSoundStore.key), isFalse);
    expect(changes, 3);
  });

  test('the preview plays the file, or Default, on the phone', () async {
    final s = sounds();
    await s.choose((name: 'a.wav', path: '/tmp/a.wav'));
    await s.preview(await s.current());
    await s.preview(null);
    await s.stopPreview();
    expect(platform.played, [(await s.current())!.path, null]);
    expect(platform.stops, 1);
  });

  test('a stored sound reads back; anything odd reads as Default', () async {
    const sound = RingSound(
      name: 'Chime',
      id: '0a1b2c3d',
      path: '/data/x/camstead-ring-0a1b2c3d.wav',
      file: 'camstead-ring-0a1b2c3d.wav',
      uri: 'content://com.mycamstead.app.ringsound/camstead-ring-0a1b2c3d.wav',
    );
    final store = RingSoundStore(secrets);
    await store.write(sound);
    expect(await store.read(), sound);
    for (final bad in [
      'not json',
      jsonEncode({'name': 'x'}),
      jsonEncode({...sound.toJson(), 'id': '../../x'}),
    ]) {
      await secrets.write(RingSoundStore.key, bad);
      expect(await store.read(), isNull, reason: bad);
    }
  });

  test('Android: only the current sound keeps a channel of its own', () async {
    final channels = _Channels([
      'doorbell',
      'doorbell.0a1b2c3d',
      'doorbell.ffffffff',
      'events',
    ]);
    platform.uri = 'content://com.mycamstead.app.ringsound/x';
    final s = RingSounds(
      store: RingSoundStore(secrets),
      platform: platform,
      channels: () => channels,
    );
    await s.choose((name: 'a.wav', path: '/tmp/a.wav'));
    expect(channels.ids, ['doorbell', 'doorbell.0a1b2c3d', 'events']);
    await s.useDefault();
    expect(channels.ids, ['doorbell', 'events']);
  });

  group('Android', () {
    const own = RingSound(
      name: 'Chime',
      id: '0a1b2c3d',
      path: '/data/x/camstead-ring-0a1b2c3d.wav',
      file: 'camstead-ring-0a1b2c3d.wav',
      uri: 'content://com.mycamstead.app.ringsound/camstead-ring-0a1b2c3d.wav',
    );

    AndroidNotificationDetails ring(RingSound? sound) =>
        ringNotificationDetails(
          channelName: 'Doorbell',
          answer: 'Answer',
          dismiss: 'Dismiss',
          hidePictures: true,
          sound: sound,
        );

    test('Default rings on the Doorbell channel with the ringtone', () {
      final d = ring(null);
      expect(d.channelId, RingAlerts.channel);
      expect(
        (d.sound! as UriAndroidNotificationSound).sound,
        RingAlerts.ringtone,
      );
    });

    test('a picked sound rings on a channel of its own', () {
      final d = ring(own);
      expect(d.channelId, 'doorbell.0a1b2c3d');
      expect(d.channelName, 'Doorbell');
      expect((d.sound! as UriAndroidNotificationSound).sound, own.uri);
      expect(d.audioAttributesUsage, AudioAttributesUsage.notificationRingtone);
    });

    test("an iOS sound (no content address) keeps Android's Default", () {
      const ios = RingSound(
        name: 'Chime',
        id: '0a1b2c3d',
        path: '/x/camstead-ring-0a1b2c3d.caf',
        file: 'camstead-ring-0a1b2c3d.caf',
      );
      expect(ring(ios).channelId, RingAlerts.channel);
    });
  });
}

class _Channels extends AndroidFlutterLocalNotificationsPlugin {
  _Channels(this.ids);
  final List<String> ids;

  @override
  Future<List<AndroidNotificationChannel>?> getNotificationChannels() async => [
    for (final id in ids) AndroidNotificationChannel(id, id),
  ];

  @override
  Future<void> deleteNotificationChannel({required String channelId}) async =>
      ids.remove(channelId);
}
